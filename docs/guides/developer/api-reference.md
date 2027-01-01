<!-- Audited — full stamp history: docs/records/audits/guides-developer-api-reference-audit-stamps.md -->

# API Reference — kasir.mu
<!-- Superseded audit marker (2026-09-08, body kept verbatim) · DSH · status: ACCURATE AFTER REPAIR (6 findings, 5 repaired) · First stamp this page ever carried; it had a footer from an earlier pass and nothing machine-readable about scope or evidence. · Refreshed the measured surface, which had rotted in eight days: registered 450→454 distinct (429 desktop / 301 tablet / 276 both, from apps/desktop-tauri/src/lib.rs and apps/mobile-tauri/src/lib.rs), discrepancies 154→158. · Corrected a header that presented a "55-entry gap" above a four-class table summing to 154 and implied one explained the other. They are different quantities; the header now states the intersection (406 names) and the identity 505−99=406, 406+48=454, which closes exactly and can be re-derived. · Replaced the 7 dead *_store_profile_scoped rows: the store→location rename moved the module to apps/desktop-tauri/src/commands/locations.rs and all seven names to their *_location_profile_* twins, verified against the file's own 8 pub async fn and their /// summaries. That also pulled 7 of the 48 undocumented commands into the page. The old rows each said "Scoped variant of create_store_profile" etc — no such unscoped command exists in either app; the only surviving store_profile names are SQLite service methods in crates/kasirmu-core/src/db/locations.rs. · Rewrote the "14 listed and not defined anywhere" row, which was the worst claim on the page: it said of its names "they do not exist", and for 7 of the 14 that is false. get_kds_order, get_kds_queue, list_kds_orders, update_kds_status and create_kds_order_from_sale are pub fn service methods in crates/kasirmu-core/src/db/kds_lines.rs and kds_orders.rs, and settings_changed_sink is a helper at apps/desktop-tauri/src/commands/sync.rs:210 whose command twin is settings_changed_sink_scoped at :811. The checker's "defined" means "annotated #[command]"; the page borrowed the tool's vocabulary without saying what the tool counts, and asserted something its own evidence contradicted. Renamed the bucket to say what it means. · Verified the 85 "not registered" bucket by re-running the comparison per name rather than trusting the label: all 85 are the legacy unscoped twins of a registered *_scoped command, i.e. the ADR #7 convention the page already documents, not rot. · A note on the repair itself: my first draft of the new locations section claimed all eight commands are registered. They are not — get_primary_location is defined but in no handler, and check-api-surface caught it by moving its own count the wrong way (85→86) inside the same edit. Documented as found, and kept listed on purpose, because this page derives from command definitions rather than handlers. · All 41 registered-but-undocumented commands were then written up on 08-09-26: each
summary taken from the command's own /// line, each availability marker read out of the
two generate_handler! lists rather than inferred. 17 rows folded into existing sections
(audit, auth, settings, staff x5, subscription x2, topology x7) and 24 as five new ones
(legal_entities 4, local_api 6, memo 7, payables 4, products_images 3), so
registered-not-listed is 0 and the page went 506 to 547 entries across 49 to 54 modules,
with zero duplicate rows. Net discrepancies 158 to 93, and every one that remains is
explained above rather than left untriaged: 86 legacy unscoped ADR #7 twins of
registered *_scoped commands, and 7 service methods in crates/kasirmu-core/src/db/kds_lines.rs
and kds_orders.rs that are listed as if they were IPC commands - two of those carry 80
and 70 references, so they are live code documented at the wrong layer, not dead names.
-->

> **Live 2026-12-08** — `check-api-surface.py` prints `registered   desktop=510 tablet=437 distinct=527`, `documented 527 entries`, and all four drift buckets 0. Derived from the `generate_handler!` registries of both clients, and it lists
> exactly the callable surface — every name here can be invoked on the shells its
> marker names, and no registered command is missing.**
>
> **Live 2026-12-26** — Specta migration has expanded far past the pilot domains
> (currency+exchange-rates+categories+audit+customers+products+analytics+inventory+reports+edc+qris+local-payment
> was the 2026-12-25 pilot scope, 115 desktop / 113 tablet; the registry header in
> `apps/desktop-tauri/src/ipc_specta.rs` lists the current domains). Do not quote a
> registry count from this page — it moves with every migration landing; re-derive with
> `sed -n '/PILOT_COMMANDS/,/^];/p' apps/desktop-tauri/src/ipc_specta.rs | grep -cE '^    "'`
> (and the `apps/mobile-tauri/` twin for tablet). Migrated commands dispatch through
> `apps/<shell>-tauri/src/ipc_specta.rs` ahead of the
> legacy `generate_handler!` list (`8adefc812`). Pilot names remain in the legacy
> lists, so the registry-derivation method above is unchanged, but
> `generate_handler!` is no longer the sole dispatch path. Re-run
> `check-api-surface.py` before quoting counts — the 2026-12-08 tuple above is dated. Regenerated 31-08-26, reconciled against reality 08-09-26. The then-current
> registered surface is **454 distinct commands** (re-measured 08-09-26; 429 in
> `apps/desktop-tauri/src/lib.rs`, 301 in `apps/mobile-tauri/src/lib.rs`, 276 in
> both) — a point-in-time record, kept as written. **Re-measured 2026-09-14: 478
> distinct registered commands — 453 in `generate_handler!` at `apps/desktop-tauri/src/lib.rs:1362-1916` <!-- dead-ref: ok: the range MOVED (it read :845-1340 when this was written on 2026-09-14) and the count is stale with it: check-api-surface.py now reports desktop=510 tablet=437 distinct=529. Left as the dated record it is -- the 2026-09-29 note below re-measured every number on this page -->, 322 in
> `apps/mobile-tauri/src/lib.rs:445` <!-- dead-ref: ok: a prose span inside the handler list, not a symbol -->, 297 in both shells** — printed by
> `python .agents/skills/docs-auditor/scripts/check-api-surface.py`, whose first line is
> `registered   desktop=453 tablet=322 distinct=478`; the 297-both figure is NOT printed
> by it or by `python scripts/verify/verify-ipc-parity.py` (which agrees per shell: 453 registered
> desktop, 322 tablet, EXIT 0) and comes from intersecting the two `generate_handler!`
> lists. **As at 2026-09-14 — superseded by the 2026-09-29 note below, which re-measured every number here.** The page's own shape was then re-derivable:
> `grep -c '^### `commands::' docs/guides/developer/api-reference.md` = 54 sections,
> `grep -cE '^- \*\*`' docs/guides/developer/api-reference.md` = 547 rows, and the `(N)` on every
> section header sums to 547 with zero sections whose annotation disagrees with their own
> row count. **What did move then: 25 registered commands had no row** (the bucket
> was 0 on 08-09-26), so "every one of the registered commands has a row" was true only
> of the 08-09-26 set — and it is true again (2026-12-08: four buckets 0, distinct=527).
> below. The 41 that were missing were added 08-09-26 — five
> new sections (`commands::legal_entities`, `local_api`, `memo`, `payables`,
> `products_images`) plus 17 rows folded into existing ones. Each summary is that command
> own `///` line copied from the source, and each [D]/[T]/[D+T] marker was read out of the
> two `generate_handler!` lists rather than inferred.
> dead-ref: ok: the two `lib.rs` line coordinates above are the 2026-09-14 snapshot and no
> longer land on the `generate_handler!` registry. Re-derived 2026-10-19, re-pointed 2026-12-10: the desktop registry
> runs `apps/desktop-tauri/src/app_builder.rs:49` and the tablet one
> `generate_handler!` at `apps/mobile-tauri/src/app_builder.rs:74`. The counts in the paragraph also moved:
> `python .agents/skills/docs-auditor/scripts/check-api-surface.py` prints
> `registered   desktop=500 tablet=428 distinct=519` (was 453/322/478). The paragraph is kept
> as written because it is a dated record, but its coordinates are historical, not live.
>
> The two sets overlap completely, and the arithmetic closes — but on **different numbers
> than the ones this paragraph used to quote**, so it is restated as measured 2026-12-09:
> **527 documented module rows = 527 distinct registered commands + 0 registered-but-undocumented**,
> with the 93-entry "not wired" bucket now **empty** (86 listed-but-unregistered and 7
> listed-but-not-commands both reached 0 by 2026-10-27, the seven having moved out to the
> non-command table at the foot of the page). The old identity — `547 − 93 = 454` — was
> written when both buckets were populated; it stopped closing when they emptied, which is
> the equation doing the job it was written for. Re-derive both sides before quoting either:
> `check-api-surface.py` prints the registered side, `grep -cE '^- \*\*\`'` on this page
> prints the documented side, and they must be equal.
> **A correction recorded:** an earlier header asserted a "55-entry gap" and then presented a four-class table summing to 154 underneath
> it, which cannot both be true — 55 is a difference of set sizes while 154 is a count of
> discrepancies in four directions, and the two were being read as one number. Stating the
> intersection makes the claim checkable; the gap framing hid an inconsistency.
>
> Measured 08-09-26 with `--full`; re-derive before repeating any figure here.
>
> | Class | Count | What it means |
> |---|---|---|
> | Marker wrong | **0** (was 11) | Eleven rows said `[D]` or `[T]` for commands present in **both** `generate_handler!` lists: `version`, `get_brand_settings`, `test_sync_connection`, `list_workspaces`, `list_workspace_screens`, `discover_hardware_scoped`, `list_all_features_scoped`, `display_show_scoped`, `display_clear_scoped`, `list_displays_scoped`, `get_cart_deduction_location_scoped`. Verified independently against both `lib.rs` handler lists before changing any of them. The worst kind of error on this page, because an availability marker is exactly what a caller reads to decide whether a call exists on their shell. |
> | Listed but **not registered anywhere** | **0 today** (86 on 08-09-26) | A real `#[command]` fn that no `generate_handler!` includes, so the front-end cannot invoke it. **RE-MEASURED 2026-10-27: this bucket is now EMPTY** — `check-api-surface.py` reports `listed, not registered anywhere : 0`, and the same for the other three. Read the 86 as the size of the problem when it was found, not as a present-tense claim; the paragraph below it was written against that 86 and its `get_primary_location` example no longer appears in the bucket. 85 of the 86 are the legacy unscoped twins of an existing `*_scoped` command — checked: for every one of the 85, `<name>_scoped` IS registered — which is the ADR #7 convention described at the foot of this header, not rot. The 86th is `get_primary_location`: defined at `apps/desktop-tauri/src/commands/locations.rs:100`, wired into no handler, listed as found and explained in full in the `commands::locations` note. Verified 08-09-26 by re-running the comparison name-by-name rather than trusting the bucket; the split stated 09-09-26 because "Count 86" above "All 85 are…" read as a self-contradiction inside one cell. |
> | Listed and **not defined as a command** | **0 today** (7 on 08-09-26) | Not commands, and the page no longer presents them as ones. **RE-MEASURED 2026-10-27: these rows have MOVED OUT of the module sections entirely** — they now live in the "Documented as non-commands before, moved here (8 names)" table at the foot of the page, so `check-api-surface.py` no longer counts them in this bucket (it reports 0). The sentence below describes where they sat before that move. When they were in place, each of the 7 rows carried `[not an IPC command]`: five are `pub fn` service methods in `crates/kasirmu-core/src/db/kds_lines.rs` / `kds_orders.rs` (`get_kds_order`, `get_kds_queue`, `list_kds_orders`, `update_kds_status`, `create_kds_order_from_sale`), `settings_changed_sink` is a plain helper at `apps/desktop-tauri/src/commands/sync.rs:66` wired at `:139`, and `recover_pending_topology_apply_at_startup` is an internal startup routine. Six of the seven have a real `*_scoped` command twin, named on the row; the seventh has none. All seven are kept listed because callers exist for them — two of the kds six carry 80 and 70 references apiece — but a reader deciding what the front end may call must look at the marker, not the name. Earlier revisions of this row asserted 'these do not exist', which was false for 7 of 14 names: the checker's `defined` set means *annotated `#[command]`*, and the page had borrowed that vocabulary without restating it. The seven genuinely-gone `*_store_profile_scoped` rows are no longer here at all — the store→location rename (09-06→09-08) replaced them with `commands::locations`. |
> | Registered but **not listed** | **0** (was 48) | **Closed on 08-09-26.** Every registered command now has a row: 17 folded into existing sections (`commands::topology` +7, `commands::staff` +5, one each into `audit`, `auth`, `settings`, and `commands::subscription` +2) and 24 as five new sections (`commands::legal_entities`, `commands::local_api`, `commands::memo`, `commands::payables`, `commands::products_images`). Each summary is that command's own `///` line copied from source and each marker read out of the two `generate_handler!` lists, so this bucket is the one that can be re-derived rather than re-believed. It was 44 on 31-08-26 and 48 by 08-09-26 — it grows by itself, because commands land faster than the regeneration does. |
>
> Reproduce every number above with
>
> ```bash
> python3.12 .agents/skills/docs-auditor/scripts/check-api-surface.py   # exit 0 since 2026-09-29
> ```
>
> It parses `generate_handler![...]` in each `lib.rs` for the registered set, every
> `#[command]` fn under `src/` for the defined set, and the entry lines of this page for
> the documented set, then reports the four classes separately. It is now
> wired into `check.sh`, `gates.json` and CI (`dev-ci.yml#ci-docs-drift`), because as of
> 2026-09-29 the page is green against it: all four classes are zero, so the gate starts
> life passing rather than muted. The count still moves with the code:
> it was 154 on 31-08-26, 158 by 08-09-26, entirely because 4 new command groups landed
> (`memos`, `payables`, `legal_entities`, `local_api`) without a doc row each. Do not
> hardcode a target number into CI; derive it.
>
> **Count note 2026-09-14 · DSH · comment-only pass ·** the four-class table above is
> dated 08-09-26 and is left as written; today the same command prints
> `marker wrong : 0`, `listed, not registered anywhere : 86`,
> `listed, not defined anywhere : 8`, `registered, not listed : 25`,
> `DRIFT: 119 discrepancies` and exits 1. Two of those moved against the table: the
> not-defined bucket is 8 not 7 because `rotate_encryption_key` joined it (its row is now
> marked, above), and registered-not-listed reopened from 0 to 25 — the arithmetic identity
> that used to close (547 documented − 94 unwired = 453 listed-and-registered, + 25
> registered-not-listed = 478) now leaves 25 commands registered in a handler list with no
> row on this page. They come from 12 command modules, not one new group — measured
> 2026-09-14 by grepping each name the checker prints back to the file that defines it
> under `apps/*/src/commands/` (both shells collapsed onto one basename, so a command
> living in both clients counts once): `fiscal.rs` 5, `receipt_format.rs` 3, then 2 each
> in `regional`, `qris_auto`, `local_payment`, `sync`, `locations`, `kds_routing`,
> `auth` (7 × 2 = 14), and 1 each in `tax`, `subscription`, `audit` — 5 + 3 + 14 + 3 = 25,
> which is the whole bucket and re-derives from the checker's own name list.
> Those 25 rows were NOT written here: this pass was scoped to counts, and
> adding summaries for 25 commands from their `///` lines is a separate change. Until then
> this page is complete for 453 of 478, not for all of them.
>
> Each entry shows availability — **[D+T]** both clients, **[D]** desktop-only,
> **[T]** tablet-only — followed by the command's own `///` summary line. The
> `*_scoped` / unscoped split is the ADR #7 multi-store convention: the scoped
> variant resolves the store from the session token; the unscoped variant is the
> legacy global-DB path (deprecated where a scoped twin exists). For full parameter
> and return types, read the `#[tauri::command]` fn in
> `apps/desktop-tauri/src/commands/<module>.rs` (or the tablet equivalent). All
> commands return `Result<T, AppError>`. On both shells, a `platform_core::PlatformError` converted directly to `AppError` keeps its kind: a platform `Validation` refusal surfaces as `{kind:"core", subKind:"validation"}` and any other platform failure as `subKind:"platform"` — neither is relabelled `internal`. A `kasirmu_security::SecurityError` converted directly to `AppError` surfaces as `internal` on both shells, including its `PermissionDenied` variant, which does not cross as `permissionDenied`. Platform failures arriving through the bridge still surface as `internal` on both shells.

> **Count note 2026-09-29 · Buffy · repair pass ·** the page now matches the registries
> exactly: `registered desktop=481 tablet=345 distinct=496`, `documented 496 entries`,
> and `marker wrong : 0`, `listed, not registered anywhere : 0`,
> `listed, not defined anywhere : 0`, `registered, not listed : 0` — **`CLEAN: doc and
> registries agree`**, exit 0. What that took, and what it removed: 101 rows named a
> command that exists nowhere in the repo (97 were unscoped ADR #7 twins whose code has
> since been deleted, 4 were retired setup/topology names), 3 rows named a `#[command]` fn
> that no `generate_handler!` lists, 10 availability markers named the wrong shell, and 55
> registered commands had no row at all. Every name removed is accounted for under
> [Names this page deliberately does not list](#names-this-page-deliberately-does-not-list),
> with its successor or its real home, so nothing was dropped silently. This page's own
> section annotations were also wrong before this pass — four of them disagreed with their
> own row counts (`commands::hardware` said 16 over 13 rows, `products` 23 over 22,
> `settings` 29 over 28, and the header said 54 sections when there were 55) — which is
> why the table above claimed "zero sections whose annotation disagrees" and was not true.
> The `(N)` on each heading was regenerated from its own rows in this pass, and the six
> sections that had no page presence at all (`avatars`, `fiscal`, `local_payment`,
> `qris_auto`, `receipt_format`, `regional`) were added.

> **Count note 2026-10-08 · docs-auditor · repair pass ·** the page is green against the
> checker again, and the drift it had accumulated since 2026-09-29 is named here so it can
> be dated rather than re-derived: `registered desktop=493 tablet=413 distinct=511`,
> `documented 511 entries`, and `marker wrong : 0`, `listed, not registered anywhere : 0`,
> `listed, not defined anywhere : 0`, `registered, not listed : 0` — **`CLEAN: doc and
> registries agree`**, exit 0. Two classes had reopened, and both trace to the same cause:
> the tablet shell gained a large body of commands without a doc row each. **54 rows carried
> the wrong availability marker** — every one said `[D]` for a command that is now in BOTH
> `generate_handler!` lists, so each became `[D+T]`. They are not one feature: `edc` (8),
> `inventory` (17), `kds` (4), `regional` (1), `shifts` (7), `locations` (9), `products_images`
> (1), and `auth::verify_pin` (1). The registration commit is `6fe57ba17` ("register shifts,
> inventory, kds, edc, locations, and pin commands for tablet parity"); one further pair
> (`edc_inquiry`, `edc_settle`) arrived with `656f109a0`. **10 registered commands had no
> row**: `edc_inquiry`, `edc_settle` (→ `commands::edc`), `export_diagnostics`,
> `get_storage_health`, `record_crash_report` (→ `commands::health`),
> `get_sale_statutory_number_scoped`, `issue_tax_invoice_scoped` (→ `commands::fiscal`), and
> the three Android updater commands `check_app_update`, `start_apk_download`,
> `prepare_and_launch_update`, which got the page's first **`commands::updater`** section
> because the module had none. Those three are `[T]` — the updater is tablet-only by design
> (it streams an APK and hands off to the Android package installer), matching its
> desktop-section allowlist entry in `scripts/ipc-parity-allowlist.json`. One row's PROSE was
> also stale, not just its marker: `get_active_market_profile_scoped` said "Desktop-only:
> registered in `apps/desktop-tauri`, not in the tablet shell" while the tablet registers it
> at `apps/mobile-tauri/src/lib.rs:1331`; the marker and the sentence are both corrected. <!-- dead-ref: ok: verified 2026-10-19; lib.rs:1331 IS get_active_market_profile_scoped, the symbol the sentence names; the neighbour anchor read `fiscal` from the line below -->
> Section counts moved with the rows: `edc` 9→11, `fiscal` 5→7, `health` 9→12, and the new
> `updater` section holds 3. Verified by an independent parser over both `generate_handler!`
> lists that reproduced `493/413/511` exactly.

> **Count note 2026-10-11 · docs-auditor · repair pass ·** the page is green against the
> checker again: `registered desktop=500 tablet=428 distinct=519`, `documented 519 entries`,
> and `marker wrong : 0`, `listed, not registered anywhere : 0`,
> `listed, not defined anywhere : 0`, `registered, not listed : 0` —
> **`CLEAN: doc and registries agree`**, exit 0. Six registered commands had no row,
> accumulated since 2026-10-08, and all six are in BOTH shells: three recipe commands
> (`delete_recipe_scoped`, `get_recipe_scoped`, `set_recipe_scoped`, defined in
> `apps/*/src/commands/products.rs`) which bring `commands::products` from 12 to 15, and
> three QRIS listener commands (`get_qris_listener_status_scoped`,
> `open_qris_listener_settings_scoped`, `simulate_qris_notification_scoped`, defined in
> `apps/*/src/commands/qris_listener.rs`) which had no section at all and now get the
> page's **`commands::qris_listener`**. Each summary is taken from the command's own `///`
> line and each `[D+T]` marker read out of both `generate_handler!` blocks, not inferred.

## Identity exactness

Minted or verbatim-matched identities must be exact: blank, padded, interior-whitespace, or control-character spellings are refused rather than trimmed into another identity. This applies across staff role, shift, offline item, terminal, feature/profile/store/instance, legal-entity, topology/workspace, licence machine/trial/bundle/fingerprint, and portable-settings identities. Usernames are the deliberate exception: they trim and lowercase first, then refuse an empty or control-character result; an interior plain space is part of the spelling and is kept (tab/newline refuse as control characters). Tolerant stored/profile values trim padding but blank/control values are absent. Licence renewal preserves two exceptions: a blank tenant means unactivated, and an empty machine ID remains the old-client undecidable spelling. Build-integrity verdicts are the exception on the licence side: the stored and looked-up machine id is trimmed so padding cannot hide a mismatch. Terminal lookup and mirror doors (`Store::get_terminal`, `get_terminal_by_device_id`, `ensure_terminal_addressable`, and the modules-terminal `get_terminal`) refuse blank, padded, or control-character spellings with `Validation` — never resolving a shared blank row, secret included — whether the inexact spelling arrives as the argument or is already stored in the row: core `list_terminals`, `get_terminal`, and `get_terminal_by_device_id` refuse a stored inexact `id` or `device_id` on projection (so one legacy inexact row fails the whole list rather than projecting), and the modules-terminal `get_terminal` refuses a stored inexact `name` or `device_id` the same way (a blank, padded, or control-bearing stored name refuses `Validation` on `name`, secret included; an interior plain space in the name still resolves). `ensure_terminal_addressable` additionally refuses a blank, padded, or control-bearing `tenant_id` or bound location before writing, refuses a covering row whose stored `id`/`device_id` is inexact, and refuses — `Validation` on `tenant_id`, "terminal row belongs to another tenant", writing nothing — when the row covering the device (device identity first) or id belongs to another tenant, rather than rebinding that tenant's terminal. The non-projection doors (row-id resolution, bound location, index id/code, ping/delete, binding read/clear) likewise refuse an inexact argument or stored identity rather than exact-matching a legacy blank/padded/control row; a blank identity in row-id resolution stays the absent spelling and resolves to `None`. An interior plain space exact-matches so legacy terminal ids keep working; that interior-space allowance is specific to those doors. Blank or whitespace-only stored secrets read absent at the platform settings getters too (sync API key, sync terminal device secret, PostgreSQL password, exchange-rate API key; padded real values verbatim). A blank or whitespace-only stored `terminal_secret` is absent, never an empty credential: core terminal reads (`list_terminals`, `get_terminal`, `get_terminal_by_device_id`) and the modules-terminal `get_terminal` present it as `None`, and core `create_terminal`/`update_terminal` store a blank secret as NULL, so no door can mint a credential any blank presentation matches. A padded real secret is exact credential material and round-trips verbatim, never trimmed. The modules-terminal `get_terminal` projection is exact for inactive rows too: a deactivated terminal (`is_active` exactly 0) still projects its stored secret alongside `is_active = false`, so a caller can tell a switched-off register presenting its correct secret from an unknown or uncredentialed one. A NULL in a required modules-terminal column (`name`, `device_id`, `is_active`, `created_at`, `updated_at`) likewise refuses naming the column rather than defaulting — secret included; NULL `terminal_secret`/`last_seen_at`/`metadata` still read absent. A stored value of the wrong SQLite type in any projected column — a REAL `is_active`, or a BLOB where the writers land TEXT (`name`, `device_id`, `terminal_secret`, `metadata`, `created_at`) — refuses outright naming the column rather than being cast into a plausible terminal. Core `list_terminals`, `get_terminal`, and `get_terminal_by_device_id`, and the modules-terminal `get_terminal` likewise, refuse a stored `is_active` outside {0, 1} with `Validation` on `is_active` — secret included — rather than reading any nonzero value as active, so no door can present as live a terminal the exact-match eligibility gates (`is_active = 1`) treat as inactive; one such row fails the whole core list rather than projecting. Staff projection doors do the same for user rows: core `list_users`/`list_users_bounded`, `get_user`, `get_user_by_username`, and `list_trashed_users` refuse a stored user `is_active` outside {0, 1} with `Validation` on `is_active` — `pin_hash` included, so the login door behind `get_user_by_username` refuses such a row rather than authenticating it, and one bad row fails the whole roster/trash list; the `is_active = 1` liveness and quota gates already treat it as inactive, and `open_shift` reads it as deactivated (`Validation` on `user_id`). The modules-staff `StaffRepository::get_user` refuses the same stored user `is_active` outside {0, 1} with `StaffError::Validation` on `is_active` ("user is_active must be 0 or 1, got {stored}") — `pin_hash` included, so that door cannot present as live a user the `is_active = 1` gates treat as inactive. KDS projection doors do the same for device and rule rows: core `get_kds_device`, `list_kds_devices_for_restaurant`, and `list_kds_routing_rules` refuse a stored `is_active` outside {0, 1} with `Validation` on `is_active`, one such row failing the whole list, rather than reading any nonzero value as a live device or rule; a stored `station_ids` that is not a JSON string array likewise fails the device get/list doors with `Internal`. EDC terminal projection doors match: core `list_edc_terminals` and `get_edc_terminal` refuse a stored `is_active` outside {0, 1} with `Validation` on `is_active` (one such row fails the whole list), and `update_edc_terminal` refuses the same row at its existence probe before writing, so an update cannot repair it — delete remains available. `list_active_edc_terminals` is the exception in form only: it filters `is_active = 1` in SQL, so a non-boolean row is never projected or registered as a driver. Product, variant, fiscal-scheme, payment-gateway, inventory-location, and role-holder doors do the same. Core product projections (`list_products`/`list_products_bounded`, `list_products_for_store`, `list_warehouse_products`, `list_warehouse_products_at_location`, `get_product`, `lookup_product_with_details_by_barcode`, `get_product_by_barcode`, and the in-transaction read-back in `update_product`) refuse a stored `is_active` or `track_serial` outside {0, 1} with `Validation` on the offending field (`track_serial` reported first when both are bad; message `0 or 1, got {stored}`), one such row failing the whole list rather than projecting as active or serial-tracked; the modules-inventory `get_product` refuses either field the same way with `InventoryError::validation`; it likewise refuses a stored `version` below 1 with `InventoryError::validation` on `version` ("version must be positive, got {stored}") — the optimistic-concurrency token is minted at 1 and the column carries no CHECK, so a rewound token from a restored or imported row must not reach a writer that could CAS-match it. `list_product_variants`/`get_product_variant`, `list_fiscal_schemes`, `list_inventory_locations`, and `role_holders` (the holder user's `is_active`) refuse a stored `is_active` outside {0, 1} with `Validation` on `is_active`, one bad row failing the whole list. `deactivate_inventory_location` refuses the same stored value with `Validation` on `is_active` instead of treating it as active-and-deactivatable. Payment-gateway reads (`get_payment_gateway`, `list_payment_gateways`) refuse it before the config is decrypted or projected; `list_active_payment_gateways` filters `is_active = 1` in SQL, so a non-boolean row is never projected there. The checkout serial lookups `get_product_track_serial` and `get_products_track_serial_batch` refuse a stored `track_serial` outside {0, 1} with `Validation` on `track_serial`, one bad row failing the whole batch. Tax-rate and payment-rail doors do the same. Core `list_tax_rates` and `get_tax_rate`, the scoped resolver `resolve_tax_rate_for_location`, and the modules-tax `TaxRepository::get_tax_rate`/`list_tax_rates` refuse a stored `is_default` or `is_inclusive` outside {0, 1} with `Validation` on the offending field (`is_default` reported first; message `0 or 1, got {stored}`), one such row failing the whole list or resolve rather than projecting as default or price-inclusive — the resolver projects every active candidate in scope before tier and window selection, so a bad flag on a lower-tier or out-of-window candidate refuses too. `get_default_tax_rate` filters `is_default = 1` in SQL, so a non-boolean `is_default` simply never reads as the default there; a non-boolean `is_inclusive` on the default row still refuses. The modules-tax repository additionally refuses a stored `rate_bps` outside `0..=1_000_000` bps with `Validation` on `rate_bps` on get/list projection, so a foreign, synced, or tampered row cannot vend a rate the authoring door rejects; one such row fails the whole list. The effective payment-rail read `local_payment_methods_for_location` refuses a stored `is_enabled` outside {0, 1} with `Validation` on `is_enabled` at either scope — a bad legal-entity row fails the whole read even where a location row overrides that rail — so the checkout tender gate behind it refuses rather than admitting a rail no boolean enabled. The compiled market profile is the exception in form only: `load_active_market_profile` takes the location row as authoritative per rail and includes the rail only when that row stores exactly `1`, so a location disable or non-boolean withholds the rail against a legal-entity enable without refusing the profile load. Loyalty and gift-card identity lookups are the resolves-to-absent variant: a blank, whitespace-only, or invisible-only (format/control characters U+00AD, U+200B–U+200D, U+2060, U+FEFF, with no visible character) loyalty account id or gift-card code returns `None` without querying (so a blank redeem can neither debit loyalty nor touch a gift-card balance, and a stored blank- or invisible-keyed row is unreachable through those doors; an identity carrying a visible character beside a format character stays real and matches byte-exactly), rather than the `Validation` refusal the terminal doors give; the raw-id gift-card twins are unchanged. Earning, get-or-create, and redeeming are the refusal variant: a blank or missing customer id answers `NotFound` for the customer, even beside a stored blank customer row, and an erased customer is refused `Validation` on `customer_id` at all three doors (erasure forfeits the balance, so no fresh redeemable value mints onto the tombstone, get-or-create neither mints nor hands back an existing account, and redeem refuses even the idempotent replay of a pre-erasure redemption); the loyalty projection writers skip erased rows, and the pure account read stays ungated. Raising a new receivable for an erased customer refuses the same way — the tombstone cannot take on new debt, directly or through a credit checkout settlement — while an already-existing receivable stays returnable by its idempotency key. Stored negative loyalty points/lifetime, gift-card balances, and customer `loyalty_points`/`total_spent_minor` (core `row_to_customer` and modules-crm `get_customer` alike; no CHECK constraint guards legacy rows) floor at zero on read at those doors, the loyalty projection writers store `MAX(points,0)`, and earn/top-up bases floor the same way, so a negative stored value can neither be spent against nor swallow the next credit. Planting one is refused at the doors that carry balances: modules-crm `create_customer_tx` refuses a negative `loyalty_points` or `total_spent_minor` by name (`Validation` on the field, loyalty points reported first when both are negative) before any insert, matching the import preflight; the scoped runtime create carries no balances and starts at zero. The PostgreSQL twins match: the `pg_bool` helpers in kasirmu-api (product `track_serial`/`is_active`) and the cloud sync store (snapshot product, tax-rate, and user flags) refuse a stored `BIGINT` outside {0, 1} naming the column, rather than projecting 2/−1 as true while `= 1` gates read the same row as inactive. Cloud location sync ingest likewise accepts `is_primary` only as a boolean or exact 0/1 and refuses any other integer by name instead of coercing it to a primary flag the producer never set. Since 2026-12-29 the schema backs these doors: 29 of 32 boolean-shaped columns carry `CHECK (col IN (0, 1))` (migration `20261229_boolean_check_constraints.sql`; the three exempt columns are priority-ordering integers), pre-existing corrupt rows were repaired fail-closed to 0 and logged in `boolean_repair_log`, and pre-existing PostgreSQL databases converge the same way with named `chk_<table>_<column>_boolean` constraints. The exact read refusals remain as defense in depth for tampered/restored material a CHECK cannot vouch for. Promotion and bundle reads (`list_promotions`/`get_promotion`/`get_active_promotions`, `list_bundles`/`get_bundle`/`get_bundle_by_sku`) refuse a stored `active` outside {0, 1} with `Validation` on `active`, as does the location sync upsert for a stored `is_primary`. The row-mapper projections refuse by column name through a `Db` error instead: location list/get/delete (`is_primary`; `get_primary_location` still resolves the exact-1 row), table list/get (`active`), terminal-override reads (`enabled`), workspace-instance list/get (`is_default`), KDS order projections (`priority`), remote-failure list (`dead_lettered`), and topology revision summaries (`pinned`). Sync-pull snapshot rows likewise refuse a non-boolean JSON value for `track_serial`, `is_active`, `is_default`, or `is_inclusive` by field name — numeric 0/1 refuse too; the wire contract is boolean-only. The SQLite twins match the PostgreSQL ones: cloud snapshot reads (`sqlite_bool` — product `track_serial`/`is_active`, tax-rate `is_default`/`is_inclusive`, user `is_active`) and the api topology revision `pinned` flag refuse a stored integer outside {0, 1} naming the column instead of projecting it as true. The one fail-soft door is cloud outbound webhooks: a corrupt endpoint `active` flag warns and delivers nothing, treated as inactive until repaired, rather than refusing the endpoint list. Invisible-only (format-character) terminal identity likewise refuses.

**A trashed role grants nothing.** Grant-deciding reads resolve the role live (`Store::get_live_role`/`role_is_live`): `authorize_with` denies a holder whose resolved role (assignment first, `users.role_id` fallback, no fallback to the other spelling while it is trashed) is in the trash with the same `PermissionDenied` ("role {id} not found") as a missing role, `is_active_owner` is false for a trashed owner role, and workspace bypass/type grants list and admit nothing — while an explicit user assignment, the user's own grant, still admits, and an absent role row keeps the id-based workspace resolution (a store database may carry no role rows; only a row proven trashed refuses there). Caller-side staff-policy and import-authority grants likewise read the caller's role live, Owner exemption included. The same live-role rule bounds staff reach: a trashed (or absent) Owner/Admin role row confers no org-global staff reach, and restricted reach likewise refuses with the staff-scope refusal when the assignment's holder has no user row or the assignment role is trashed or missing. Last-owner protection likewise reads both spellings of the target's role — `users.role_id` and the assignment row — before refusing a demotion or deactivation. Target-side subset checks stay unfiltered, because a restored role revives whole and handing it out needs the same authority as its grants. `get_role` remains unfiltered for trash and roster rendering. A trashed-but-held role arrives only via a crafted write or sync-applied tombstone — the authoring door refuses to trash a referenced or preset role — and `seed_default_roles` un-trashes the presets it owns so such a tombstone cannot brick every holder with no in-app recovery. Last-owner protection triggers on either role spelling, but its census counts effective Owners only (assignment first, `users.role_id` for a legacy row without one), so a phantom Owner whose assignment was demoted does not inflate the count; self-role changes are likewise judged against the effective role — naming the stale `users.role_id` spelling refuses, re-saving the effective role is allowed. The scope door refuses re-scoping the sole effective Owner below org-wide (`global` over the organization) with `PermissionDenied`, the twin of the demote/deactivate guard.

<!-- regenerate: parse generate_handler! in both lib.rs for the surface, and the /// doc comments in commands/*.rs for the summaries -->
### `commands::analytics` (7)

- **`create_receivable_scoped`** [D+T] — Raise a receivable (a customer debt). ADR #7. A new receivable for an erased customer is refused `Validation` on `customer_id`; an already-existing receivable stays returnable by its idempotency key. Requires `receivables:create`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.
- **`get_ap_aging_report_scoped`** [D] — Generate the accounts payable aging report. ADR #7. Requires `payables:view`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_ar_aging_report_scoped`** [D+T] — Generate the accounts receivable aging report. ADR #7. Requires `receivables:view`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_customer_receivables_summary_scoped`** [D+T] — Get a customer's outstanding kasbon summary. ADR #7. Requires `receivables:view`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_receivable_scoped`** [D+T] — Fetch one receivable by ID. ADR #7. Requires `receivables:view`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_staff_analytics_daily_scoped`** [D+T] — Per-day shift + sales series for one staff member over `[from, to]`.
- **`get_staff_analytics_scoped`** [D+T] — Per-staff shift + sales summary for the session's store over `[from, to]`.

### `commands::audit` (8)

The audit doors enforce the Premium+ audit tier, then `audit:view` (list/security-list/review-status/mark-reviewed) or `audit:export` (both CSV exports), before any read or write.

- **`export_audit_log_scoped`** [D+T] — Export the session store's audit log to CSV (AUD-09).
- **`get_audit_review_status_scoped`** [D+T] — Fetch the session store's latest review checkpoint + unreviewed count
- **`list_audit_log_scoped`** [D+T] — Fetch audit log entries scoped to the session's store (AUD-01).
- **`list_customer_receivables_scoped`** [D+T] — List receivables for a specific customer. ADR #7. Requires `receivables:view`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`list_receivables_scoped`** [D+T] — List receivables, newest first; `status` optionally filters to one lifecycle state. ADR #7. Requires `receivables:view`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before the status filter is parsed, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`list_security_events_scoped`** [D+T] — Read the ORGANIZATION-level security trail — logins, logouts and staff account changes — from the GLOBAL identity database.
- **`mark_audit_reviewed_scoped`** [D+T] — Persist a server-side review checkpoint for the session's store (AUD-04).

- **`export_security_events_scoped`** [D+T] — Export the ORGANIZATION-level security trail to CSV (owner ruling D61-7, D84).

### `commands::auth` (13)

- **`create_session`** [D+T] — Create a new session and return an opaque session token. The picker-ticket holder must be on the live roster: a trashed (`deleted_at` set, `is_active` never cleared) or deactivated account is refused with the same uniform `Invalid` ("User does not have access to this workspace instance") as a holder with no instance access, so a dead account reads identically to no access and mints nothing.
- **`destroy_session`** [D+T] — Destroy an active session, invalidating the token.
- **`has_users`** [D+T] — Check whether any staff accounts exist in the database.
- **`impersonate_user_scoped`** [D+T] — Begin an operator impersonation session for support. The caller must present a valid operator session that holds the `operator:impersonate` capability. Both accounts must be live: a missing, trashed, or deactivated target is refused `Invalid` ("no such user: {id}") — dead reads as missing — and a non-live operator (the trashed-but-active shape; a deactivated operator already fails the capability gate) is refused `PermissionDenied` ("operator not live"), target checked before operator, both before the tenant-scope check, the `impersonate.start` audit event, and the mint, so a refused impersonation records nothing and mints nothing.
- **`print_kasbon_settlement_slip_scoped`** [D+T] — Print a Kasbon (receivable) settlement slip. ADR #7.
- **`record_receivable_payment_scoped`** [D+T] — Record a payment collected toward a receivable. ADR #7. Requires `receivables:collect`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal. With the `receivable` control mapping active, posts a balanced settlement journal (debit tender, credit receivable control) in the same transaction; a missing/inactive tender mapping rolls the payment back (`Validation` on `ledger`).
- **`refresh_picker_ticket`** [D+T] — Mint a fresh picker ticket for a caller who already holds a valid session token.
- **`session_keepalive`** [D+T] — Refresh the current session's TTL so long-lived screens stay signed in. Session resolution on both shells re-checks expiry under the write lock, so a session refreshed between a resolver's fast-path check and its slow path is honoured rather than rejected; a still-expired session is removed and rejected with `InvalidSession`, as is an unknown token. The holder is re-read live before extension: a trashed or deactivated holder is refused `InvalidSession` and evicted, so a dead account cannot ping its token forever (a busy identity DB fails open, the same backstop posture as picker-ticket refresh). Expiry is always bounded: the effective TTL from `session.ttl_seconds` is trimmed of surrounding whitespace before parsing on both shells (a padded short TTL takes effect instead of falling back), falls back to 24 hours when non-positive and clamps at 366 days, so keepalive always returns `Some(expires_at)` and stamps a bounded expiry onto a legacy no-expiry entry — no setting value disables expiry. On both shells, the periodic cleanup sweep recovers a poisoned session-store lock to prune expired sessions rather than skipping every cycle; it does not clear the poison, so resolution on that store keeps failing closed (`Internal`) until restart.
- **`staff_check_username`** [D+T] — Check a username before the PIN step (STAFF-06).
- **`staff_login`** [D+T] — Authenticate a staff member by username and PIN. A holder whose role is trashed still authenticates but the session carries no permission keys; a missing role row is an `Internal` data fault.
- **`verify_pin`** [D+T] — Verify the current session user's PIN. The account is re-read live: a missing, deactivated, or trashed (`deleted_at`) account is refused `Invalid` ("user not found") before the PIN limiter is recorded or the PIN compared, so a dead account's still-live token can neither verify nor clear the limiter; a live account keeps the shared per-account limiter (5/60s, global 60/60s, recorded before comparison, cleared on a correct PIN, `Ok(false)` on a bad one).

- **`list_organizations`** [D+T] — Enumerate the Organizations (legal entities) this device knows about.
- **`switch_organization`** [D+T] — Switch the active Organization (legal entity) for an authenticated session. Full re-authentication (PIN, no credential carryover); a deactivated or trashed (`deleted_at` set, `is_active` never cleared) account is refused as not found before the PIN is compared, the same live-roster posture as `staff_login`/`verify_pin`, so a dead account's live token plus PIN cannot mint a fresh session past account revalidation. The PIN attempt is recorded in the shared per-account login limiter (5 attempts/60s, the `staff_login`/`verify_pin` bucket) before comparison and cleared on success; an armed limiter refuses `Too many attempts. Try again in {n}s.` before the PIN is compared, and wrong switch PINs arm the login/`verify_pin` lockout.

### `commands::avatars` (3)

- **`clear_avatar_scoped`** [D+T] — Clear `user_id`'s avatar back to the initials fallback. Writing your own avatar needs no grant; writing another user's requires scope-aware `staff:update` plus H3 staff reach over the target (the `update_staff_scoped` rule), refused `PermissionDenied` before any image ingest, without disclosing out-of-reach existence. On both arms the target must be on the live roster: an absent or trashed (`deleted_at`) target answers `NotFound` for the user before any ingest or write, so a pre-trash session cannot set a photo that surfaces on restore or clear the hash restore should keep; a merely deactivated target stays writable, as through `update_staff_scoped`. The holder must be live too: a deactivated self-holder, and a trashed-but-active cross-user holder who passes the `staff:update`/H3 gates, are refused `InvalidSession` before any ingest or write — session revalidation is windowed, so the gate re-reads the live roster directly; an absent or trashed target still answers `NotFound` first.
- **`get_own_avatar_scoped`** [D+T] — Read the SESSION user's own avatar hash, or null when none is set. The holder must be live: a missing, deactivated, or trashed (`deleted_at` set) account is refused `InvalidSession` before any read — session revalidation is windowed, so the door re-reads the live roster directly; no permission gate applies.
- **`set_avatar_scoped`** [D+T] — Set `user_id`'s avatar from the image at `source_path`. Same self-vs-cross-user and live-holder gate as `clear_avatar_scoped`. When the media root cannot be resolved the shim refuses `Internal` ("resolving app cache dir: media root unavailable") before any ingest, persisting nothing.

### `commands::branding` (6)

- **`get_brand_settings`** [D+T] — Load all brand settings at once.
- **`get_brand_settings_scoped`** [D+T] — Load all brand settings resolved from a session token. ADR #7.
- **`pick_logo_file_scoped`** [D] — Open a native file picker filtered to image files and return the picked path (SETTINGS_EDIT).
- **`set_brand_logo_path_scoped`** [D+T] — Set the brand logo path (scoped — two-phase db access). A non-absolute app-data resolution is refused rather than widening logo containment to the launch working directory.
- **`set_brand_primary_colour_scoped`** [D+T] — Scoped variant of `set_brand_primary_colour` (ADR #7).
- **`set_brand_store_name_scoped`** [D+T] — Scoped variant of `set_brand_store_name` (ADR #7).

### `commands::browser` (2)

Both shells gate the opener door the same way: only an absolute `https` URL on a public host, with no embedded credentials and no whitespace/control characters, is handed to the OS opener (canonical parser spelling). Loopback/LAN/link-local/metadata IP literals (including numeric and IPv4-mapped spellings), `localhost` names, single-label names, and `.local`/`.internal` names, `home.arpa` (root and subdomains), and empty-label names are refused; the reserved special-use TLDs `.test`, `.invalid`, `.example`, `.onion`, and `.alt` are refused as well; other multi-label domains are left to DNS, and the refused URL is never echoed in the error. That covers the server-supplied device-link consent URL as well as product-image search. The device-link consent URL is pinned stricter still, to Google's host, before it reaches the opener (see `crates/kasirmu-license/README.md`).

- **`open_product_images`** [T] — Open a Google Images search for a product in the default browser.
- **`open_product_images_scoped`** [D] — Open a Google Images search for a product in the default browser. Requires `products:read` (`products:update` alone is refused `PermissionDenied` before any lookup, so the door cannot be used as a catalog probe); a blank/unknown token refuses `InvalidSession`, a trashed or deactivated holder `PermissionDenied`, and an unknown SKU refuses `NotFound` ("product {sku} not found") before the opener runs.

### `commands::bundles` (6)

- **`create_bundle_scoped`** [D+T] — Create a new bundle (scoped). Requires `products:create`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.
- **`delete_bundle_scoped`** [D+T] — Scoped variant of `delete_bundle` (ADR #7). Requires `products:delete`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.
- **`get_bundle_scoped`** [D+T] — Scoped variant of `get_bundle` (ADR #7). Requires `products:read`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`list_bundles_scoped`** [D+T] — Scoped variant of `list_bundles` (ADR #7). Requires `products:read`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`lookup_bundle_by_sku_scoped`** [D+T] — Scoped variant of `lookup_bundle_by_sku` (ADR #7). Requires `products:read`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`update_bundle_scoped`** [D+T] — Scoped variant of `update_bundle` (ADR #7). Requires `products:update`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.

### `commands::categories` (4)

Category doors are gated on `products:read`/`products:create`/`products:update`/`products:delete` respectively.

- **`create_category_scoped`** [D+T] — Create category in the store resolved from a session token (CAT-01). On the tablet, a blank, padded, or control-character `id` is refused `Invalid` naming `id` after the session and `products:create` checks and before the store is opened (interior whitespace is kept as part of the spelling); the desktop/bridge twin does not yet apply this door check.
- **`delete_category_scoped`** [D+T] — Delete a category in the store resolved from a session token (CAT-01/02).
- **`list_categories_scoped`** [D+T] — Fetch all categories for the store resolved from a session token. ADR #7.
- **`update_category_scoped`** [D+T] — Update a category in the store resolved from a session token (CAT-01).

### `commands::currencies` (5)

- **`currency_info`** [D+T] — Currency info. Session-free pure lookup: the code parse is shape-only (three ASCII letters, upper-normalized — a well-formed unknown code is accepted, a malformed one refuses `Invalid`); exponents are table values (IDR 0, USD 2).
- **`get_default_currency`** [D+T] — Get default currency. A legacy padded/lowercase stored code reads back canonicalised (trimmed, uppercased); a malformed stored value is returned verbatim.
- **`get_default_currency_scoped`** [D+T] — Get the default currency in the store resolved from a session token. ADR #7. Requires `settings:read`; an unset store default reads `None` (the unscoped `get_default_currency` reads the global database instead). A legacy padded/lowercase stored code reads back canonicalised; a malformed stored value is returned verbatim.
- **`list_currencies_scoped`** [D+T] — List currencies resolved from a session token. ADR #7. Requires `sales:process` or `settings:read` on both shells (every preset holds at least one). Stored currency rows that cannot be real currencies — a non-canonical code, a non-TEXT name/symbol, or a `minor_exponent` not stored as the INTEGER exponent canonical for its code (0 for IDR/JPY/KRW/VND/CLP/ISK/HUF, 3 for KWD/OMR/BHD/JOD/TND, 2 otherwise) — read as absent; the valid currencies beside them still list.
- **`set_default_currency_scoped`** [D+T] — Set the default currency in the store resolved from a session token. ADR #7. Requires `settings:edit`; the shape-only code validation runs before the permission gate and refuses `Invalid`; the code is stored canonicalised (trimmed, uppercased), and the repository refuses a non-three-letter code with `Validation` on `code` as a backstop, previous value untouched.

### `commands::customers` (7)

- **`create_customer_scoped`** [D+T] — Create a customer in the store resolved from a session token. On the tablet, a name whose trimmed spelling contains a control character is refused `Invalid` (`name must not contain control characters`) before the session, permission, and store checks (edge padding is trimmed as paste noise; interior whitespace that is not a control character is kept); the desktop/bridge twin does not yet apply this door check.
- **`delete_customer_scoped`** [D+T] — Delete a customer from the store resolved from a session token. ADR #7.
- **`get_customer_history_scoped`** [D+T] — Get the read-only history for a customer (CUST-05). ADR #7.
- **`get_customer_scoped`** [D+T] — Scoped variant of `get_customer` (ADR #7).
- **`list_customers_scoped`** [D+T] — List customers for the store resolved from a session token. ADR #7.
- **`search_customers_scoped`** [D+T] — Search customers in the store resolved from a session token. ADR #7.
- **`update_customer_scoped`** [D+T] — Update a customer in the store resolved from a session token. ADR #7. On the tablet, a name whose trimmed spelling contains a control character is refused `Invalid` (`name must not contain control characters`) before the session, permission, and store checks (edge padding is trimmed as paste noise; interior whitespace that is not a control character is kept); the desktop/bridge twin does not yet apply this door check.

### `commands::data` (10)

`export_data`/`import_preview`/`import_data` require `settings:edit`; `create_backup_to` requires `data:export`.

- **`create_backup_scoped`** [D] — Create backup, resolved from a session token (the ungated `create_backup` was deleted 2026-12-26).
- **`export_data`** [D+T] — Export data.
- **`get_backup_status_scoped`** [D] — Get backup status, resolved from a session token (the ungated `get_backup_status` was deleted 2026-12-26).
- **`import_data`** [D+T] — Import data. Preflight refuses a package carrying a negative product price/cost, a negative customer loyalty-points/total-spent value, or a non-blank invalid customer currency code, naming the row (e.g. `package customer {id} carries negative loyalty points ({v})`); nothing is imported. Preflight also refuses a duplicate identity inside the package - category id or name, product SKU or id, sale id, customer id, user id or username, or an admitted portable settings key carrying a string value - naming the arm and identity (`duplicate {arm} identity '{identity}' in the import package; each {arm} identity may appear once. Nothing was imported.`); a hand-edited package repeating an identity is refused whole rather than applied last-wins. On import a blank fresh customer currency resolves from the store's `currency.default` (unset or unparseable reads USD), a carried code lands canonical, and an existing customer's currency is not overwritten. Apart from that duplicate-key refusal, settings rows are filtered per row, not preflight-refused: an admitted portable row must also pass the typed-value gate in the shared ingest funnel (`Settings::set_with_policy` under a filtering policy, the same gate the local tracked funnel and the sync receiving door apply), its canonical value is stored, and a value the readers cannot use (a negative `credit.max_limit`, `receipt.margin_*`, or `credit.reminder_interval`, a garbage `currency.default`, an unknown `tax.rounding_mode`) is skipped — counted as refused, never as imported, with any existing value left standing and the rest of the import continuing; the warning names the key and policy, never the value.
- **`import_preview`** [D+T] — Import preview. Runs the same preflight, so the same package values refuse here too. Both import doors open the package non-blockingly and re-check the opened handle, so a FIFO/device/directory swapped in after the initial stat refuses by name instead of hanging.

- **`create_backup_to`** [T] — Backup the database to an operator-chosen destination (tablet only).
- **`export_data_without_session`** [D+T] — Session-free export twin for the revoked state only (ADR #58): refuses unless persisted revoked-state proof exists (cached device verdict or tenant subscription in the `Revoked` lifecycle); on a healthy install use the session-gated `export_data`. Also refuses to write onto an existing file or a database file. The package is encrypted with a caller-supplied password (empty refused downstream); the revoked screen requires at least 8 characters, confirmed, before the save picker, and the merchant needs that password to import.
- **`list_restore_candidates`** [D] — List the backup generations beside the live database, each with its verdict. Candidate validation judges schema objects, not just names: a trigger is admitted only when its name and table match one of the eight migration-created guard triggers and its stored body is a single `SELECT RAISE(ABORT, '…');` — reusing an allowlisted trigger name on another table or with a writing (or raise-plus-write) body makes the candidate `Corrupt`, as do views and any other trigger, so planted schema cannot ride a genuine backup's trigger names into the live database.
- **`restore_prepare`** [D] — Request a restore of the named candidate on the next boot (gated).
- **`restore_status`** [D] — Report whether a restore request is pending beside the live database.

### `commands::edc` (10)

- **`edc_refund`** [D+T] — Refund a previously captured card transaction.
- **`edc_sale`** [D+T] — Process a card-present sale (authorize + capture in one call).
- **`edc_terminal_status_scoped`** [D+T] — Query the EDC terminal's current status. Requires `sales:process` or `settings:read`.
- **`edc_void`** [D+T] — Void a pending authorisation before capture.

- **`create_edc_terminal_scoped`** [D+T] — Create a new card-payment terminal (session-scoped).
- **`delete_edc_terminal_scoped`** [D+T] — Delete a card-payment terminal (session-scoped).
- **`list_edc_terminals_scoped`** [D+T] — List configured card-payment terminals (session-scoped).
- **`update_edc_terminal_scoped`** [D+T] — Update an existing card-payment terminal (session-scoped).
- **`edc_inquiry`** [D+T] — Query or reconcile transaction status by invoice reference.
- **`edc_settle`** [D+T] — Perform batch settlement on the EDC terminal. Requires `payments:settle`.

### `commands::email` (3)

- **`get_report_schedule_scoped`** [D] — Get the current report schedule configuration (session-scoped). Requires `reports:schedule` — deliberately not the `settings:edit` its save/send siblings require; an unknown token refuses `InvalidSession`, an ungranted or trashed holder `PermissionDenied`.
- **`save_report_schedule`** [D] — Save the report schedule configuration. Requires `settings:edit`; a refused save persists nothing.
- **`send_test_report`** [D] — Send a test report email using the currently configured SMTP. Blank or whitespace-only stored SMTP credentials read absent at every door (configured-boolean, keep-on-blank merge, config read, transport builder): a blank password sent on save is the documented clear, a blank stored username/password is no credential, and a padded real value is exact material presented verbatim, never trimmed. Requires `settings:edit`; with no SMTP configured an authorized send refuses before any transport is built. Transport TLS follows port + `use_tls`: 465 implicit, `use_tls` elsewhere required STARTTLS, otherwise plaintext (unauthenticated relay only).

### `commands::exchange_rates` (5)

- **`create_exchange_rate_scoped`** [D+T] — Create an exchange rate in the store resolved from a session token. ADR #7. Codes are trimmed/uppercased; a pair that is the same currency after normalization (e.g. `USD`→`usd`) is refused at the repository with `Validation` on `to_currency`, behind the bridge's verbatim compare. The effective date is stored canonical zero-padded; impossible dates refuse `Validation` on `effective_date`. A duplicate `(pair, effective_date)` refuses `Validation` on `effective_date` (never a raw Db/internal error), original rate untouched; use upsert to replace deliberately. A rate denominated in a stored currency row the currency list deems unusable refuses `Validation`.
- **`delete_exchange_rate_scoped`** [D+T] — Delete an exchange rate in the store resolved from a session token. ADR #7.
- **`get_latest_exchange_rate_scoped`** [D+T] — Return the latest exchange rate for a pair effective on/before the given date (forward fallback), store resolved from a session token. Pair lookups normalize codes the same way, so any accepted spelling reads its own row back. A non-padded as-of date is canonicalized the same way; an impossible one refuses. A stored unusable rate — non-positive, same-currency pair, or non-canonical (non-zero-padded / month- or day-out-of-range) effective date — is treated as absent on this and the list/latest reads, falling back to the newest usable rate.
- **`list_exchange_rates_scoped`** [D+T] — List exchange rates in the store resolved from a session token. ADR #7. Stored unusable rates (non-positive, same-currency, non-canonical-date, or denominated in a currency row that reads absent, including a non-canonical exponent) read as absent.
- **`list_latest_exchange_rates_scoped`** [D+T] — The current rate for every pair (CUR-11), store resolved from a session token. Stored unusable rates (non-positive, same-currency, non-canonical-date, or denominated in a currency row that reads absent, including a non-canonical exponent) read as absent.

### `commands::features` (4)

- **`list_all_features`** [D+T] — Fetch every known feature with its current enabled status, metadata,
- **`list_all_features_scoped`** [D+T] — Session-scoped variant of [`list_all_features`].
- **`set_feature`** [D+T] — Enable or disable a single feature flag.
- **`set_features_bulk`** [D+T] — Enable or disable multiple feature flags atomically in a single

### `commands::fiscal` (7)

Statutory number series and fiscal schemes, per legal entity. Desktop and tablet both register all seven. `settings:read` gates the four series/scheme reads, `settings:edit` the upsert, `sales:process` tax-invoice issue, `sales:view` the statutory-number read.

- **`get_document_number_sequence_scoped`** [D+T] — Read the statutory number series for one legal entity and document kind.
- **`list_document_number_sequences_for_entity_scoped`** [D+T] — The configured series for ONE legal entity (the overview's per-entity drill-down).
- **`list_document_number_sequences_scoped`** [D+T] — List every statutory number series configured for the tenant.
- **`list_fiscal_schemes_scoped`** [D+T] — List the tenant's fiscal schemes — the entity-level anchor the number series hang off.
- **`upsert_document_number_sequence_scoped`** [D+T] — Create or update the statutory number series for one legal entity and document kind.
- **`issue_tax_invoice_scoped`** [D+T] — Issue a formal statutory Tax Invoice for a sale in the store resolved from a session token.
- **`get_sale_statutory_number_scoped`** [D+T] — Read the statutory document number stamped on a sale in the store resolved from a session token.

### `commands::gift_cards` (8)

- **`freeze_gift_card_scoped`** [D+T] — Freeze a gift card (scoped).
- **`get_gift_card_balance_scoped`** [D+T] — Get the current balance of a gift card (scoped).
- **`get_gift_card_scoped`** [D+T] — Get a gift card by its card number or internal ID (scoped).
- **`issue_gift_card_scoped`** [D+T] — Issue a new gift card (scoped — requires valid session). The recorded ledger note carries the amount only, never the card number. Issue refuses a blank `created_by` and a present expiry that is not an exact RFC 3339 timestamp or has already passed, so no unredeemable card is minted.
- **`list_gift_cards_scoped`** [D+T] — List all gift cards with optional filtering by status (scoped).
- **`redeem_gift_card_scoped`** [D+T] — Redeem (spend) a gift card balance against a sale (scoped). The re-derived due cap never exceeds the sale ceiling: a negative already-tendered sum counts as nothing tendered, never as headroom above the ceiling, and a non-positive redemption amount refuses on `amount_minor` before the replay/due checks.
- **`top_up_gift_card_scoped`** [D+T] — Add value (top up) to an existing gift card (scoped). The recorded ledger note carries the amount only, never the card number.
- **`unfreeze_gift_card_scoped`** [D+T] — Unfreeze a previously frozen gift card (scoped).

### `commands::hardware` (11)

- **`discover_hardware_scoped`** [D+T] — Discover all connected USB hardware devices. Requires `sales:process` or `settings:read`.
- **`display_clear_scoped`** [D+T] — Clear a customer-facing pole display. Requires `sales:process`.
- **`display_show_scoped`** [D+T] — Show content on a customer-facing pole display. Requires `sales:process`.
- **`list_displays_scoped`** [D+T] — List all registered customer displays. Requires `sales:process`.
- **`list_scanners_scoped`** [D+T] — List all registered barcode scanners. Requires `sales:process` or `inventory:view`.
- **`open_cash_drawer_scoped`** [D+T] — Open cash drawer (scoped — requires valid session).
- **`print_receipt_scoped`** [D+T] — Print receipt. Requires `sales:process` or `reports:view`.
- **`print_edc_settlement_slip_scoped`** [D+T] — Print an EDC settlement slip. Requires `payments:settle`.
- **`print_sales_receipt_scoped`** [D+T] — Print sales receipt for the store resolved from a session token. Requires `sales:process`; drawer pulse is additionally advisory on `payments:cash`. ADR #7.
- **`start_scanner_scoped`** [D+T] — Start a barcode scanner. Requires `sales:process` or `inventory:view`.
- **`stop_scanner_scoped`** [D+T] — Stop the active barcode scanner. Requires `sales:process` or `inventory:view`.

### `commands::health` (10)

- **`get_device_id`** [D+T] — Get the stable device identifier for terminal binding. Desktop: `COMPUTERNAME` before `HOSTNAME`, blank/control candidates fall through, padding trims, `unknown-device` is the final fallback. Tablet: a persistent identity — on non-Android builds a usable `COMPUTERNAME`/`HOSTNAME` answers first (a blank `COMPUTERNAME` does not shadow `HOSTNAME`) without rewriting the stored id; otherwise the stored `device.terminal_id` (blank/control reads absent, padding trimmed and repaired), else adoption of the single provisioning row (a blank stored setting falls through to it and is repaired), else a freshly minted `android-<uuid>` that is persisted before returning — with zero or multiple provisioning rows it never picks a row, it mints. The in-memory cached identity is judged by the same strict classifier, never trusted verbatim — a padded cache is repaired in place, a blank/control-carrying cache falls through to the persistent resolve — and boot seeding applies the same judgement, so a control-carrying persisted id seeds as absent. A fresher valid cached identity also wins over a concurrent resolve: if another writer (MultiTerminal auto-registration) stamps the cache while `get_device_id` waits on the database, the resolve returns that fresher identity (padding repaired) instead of overwriting it with its own persistent answer; only an empty or garbled cache takes the resolve's candidate (`settle_device_id_cache`, `apps/mobile-tauri/src/commands/health.rs:124`).
- **`get_local_ip`** [D+T] — Get the local IP address of the machine.
- **`ping`** [D+T] — Liveness probe. Returns `Ok("pong")` if the Tauri runtime is alive.
- **`version`** [D+T] — Version.
- **`version_scoped`** [D+T] — Version info resolved from a session token. ADR #7.

- **`get_build_fingerprint`** [T] — Report this installation's APK signing-certificate fingerprint (ADR #57 §2.1).
- **`notify_memory_pressure`** [T] — Dispatched when Android OS reports memory pressure (`onTrimMemory` / `onLowMemory`); levels ≥ 10 back background sync off.
- **`export_diagnostics`** [D+T] — Export comprehensive diagnostic archive (.zip) containing system telemetry, sync status, and sanitized logs.
- **`get_storage_health`** [D+T] — Check storage capacity and low space warning: returns `availableBytes`, `totalBytes`, `thresholdBytes` (500 MiB) and `isLowSpace` (strictly below the threshold; exactly at it is not low) for the volume holding the database. The desktop shell delegates to the bridge decision (`kasirmu_bridge::health::get_storage_health`); the tablet still carries its own copy.
- **`record_crash_report`** [D+T] — Record fatal frontend or runtime crash telemetry report without sensitive PII.

### `commands::history` (7)

- **`export_daily_summary_scoped`** [D+T] — Fetch the daily sales summary for the store resolved from a session token.
- **`export_eod_report_scoped`** [D+T] — Fetch the full EOD report for the store resolved from a session token. Payment and receivable breakdowns fold to one row per tender (method trimmed and lowercased, blank filed under `other` for sales and `cash` for collections), ordered largest total first; a fold overflow refuses rather than wrapping. The headline currency is the largest slice by magnitude (a negative total carries money), not by signed total. Currency codes are trimmed/uppercased first, so spelling variants (`usd`/`USD`) are one currency for the headline, totals, voids, collections and the hourly fold (one row per hour+currency, overflow refusing). A blank/garbage stored currency code on a sale, void, collection, or hourly row refuses the whole report `Validation` on `currency` instead of denominating money in no currency.
- **`export_sales_by_hour_scoped`** [D+T] — Fetch sales-by-hour breakdown for the store resolved from a session token.
- **`get_sale_scoped`** [D+T] — Fetch a single sale by ID from the store resolved from a session token.
- **`list_sales_scoped`** [D+T] — List all sales for the store resolved from a session token, capped to the tier history window (`salesHistoryCapped` flags the cap); rows carry `displayCode` and, when stamped, `fakturPajak` on both shells.

- **`create_faktur_pengganti_scoped`** [D+T] — Create a Faktur Pengganti for an existing e-Faktur on a completed sale.
- **`stamp_faktur_pajak_scoped`** [D+T] — Stamp a DJP-approved NSFP onto a completed sale.

### `commands::inventory` (24)

- **`acknowledge_stock_alert_scoped`** [D+T] — Acknowledge a stock alert event (records who acknowledged it).
- **`active_stock_alerts_scoped`** [D+T] — Get active stock alerts for a location (enriched with product SKU/name).
- **`create_inventory_location`** [D+T] — Create a new inventory location.
- **`create_inventory_transaction`** [D+T] — Create a new manual / staff inventory transaction audit log session.
- **`deactivate_inventory_location`** [D+T] — Deactivate an inventory location (fails if contains stock or pending transfers).
- **`delete_stock_threshold`** [D+T] — Delete a stock alert threshold boundary.
- **`end_inventory_shift`** [D+T] — End an active inventory shift.
- **`finalize_sale`** [D+T] — Transition a pending sale's status to completed after payment capture.
- **`get_active_inventory_shift`** [D+T] — Retrieve the active inventory shift for the current user, if any.
- **`get_inventory_transaction`** [D+T] — Retrieve details of a single transaction, including its lines.
- **`get_low_stock_alerts_at_location_scoped`** [D+T] — Get per-location low stock alerts.
- **`get_stock_thresholds`** [D+T] — Get stock alert thresholds for a location.
- **`get_workspace_inventory_locations`** [D+T] — Get inventory location bindings for a workspace instance.
- **`get_workspace_locations_scoped`** [D+T] — Resolve locations bound to a workspace instance (unified resolver ADR-19 §10).
- **`invalidate_location_cache_scoped`** [D+T] — Invalidate the location resolver cache.
- **`list_inventory_locations`** [D+T] — List all inventory locations.
- **`list_inventory_shifts`** [D+T] — List all inventory shifts history.
- **`list_inventory_transactions`** [D+T] — List all inventory transactions.
- **`list_inventory_transactions_for_shift`** [D+T] — List inventory transactions for a specific shift (staff + location + time window).
- **`set_stock_threshold`** [D+T] — Set a stock alert threshold boundary.
- **`set_workspace_inventory_locations`** [D+T] — Set inventory location bindings for a workspace instance.
- **`start_inventory_shift`** [D+T] — Start a new inventory shift for the current user at a location.
- **`update_inventory_location`** [D+T] — Update details of an existing inventory location.
- **`void_pending_sale`** [D+T] — Void a pending sale and restore stock.

### `commands::inventory_counts` (10)

- **`add_count_line_scoped`** [D+T] — Add a line to an editable count in the session's store.
- **`complete_stock_count_scoped`** [D+T] — Complete a count and attribute generated adjustments to the session user. Completion refuses with `Validation` on `sku` when two counted lines name the same SKU (each counted line claims the product total, so applying duplicates would be arbitrary last-wins); the refusal rolls back and leaves the count open for the duplicate to be removed or merged. Uncounted duplicate lines do not block completion.
- **`create_stock_count_scoped`** [D+T] — Create a stock count in the session's store and attribute it to the session user.
- **`get_count_lines_scoped`** [D+T] — Fetch lines from a count in the session's store.
- **`get_stock_count_scoped`** [D+T] — Fetch one stock count from the session's store.
- **`list_stock_adjustments_scoped`** [D+T] — List adjustments from the session's store.
- **`list_stock_counts_scoped`** [D+T] — List stock counts from the session's store.
- **`remove_count_line_scoped`** [D+T] — Remove a line belonging to an editable count in the session's store.
- **`update_count_line_scoped`** [D+T] — Update a line belonging to an editable count in the session's store.
- **`update_stock_count_status_scoped`** [D+T] — Move an editable count to `in_progress` or `cancelled`.

### `commands::desktop_link` (8)

> Added 2026-09-20: these three shipped with ADR #54 §2.5 and were never listed here. The
> `check-api-surface.py` checker had been unable to run since `apps/desktop-client` was renamed,
> which is why nothing noticed; reviving it is what surfaced them.

- **`link_device_google`** [D+T] — Link this device to the account that signs in with Google. A success naming no account (blank tenant or email) is refused as an internal error with nothing stored. On both shells the answered tenant id is trimmed, spelled as the store leg records the binding (`trimmed_identity_ref`, `foundation/src/identity.rs:73`; `link_device_google`, `apps/desktop-tauri/src/commands/desktop_link.rs:32`, `apps/mobile-tauri/src/commands/desktop_link.rs:28`), so the wizard never provisions under the padded wire spelling.
- **`link_device_email_request`** [D+T] — Email a 6-digit code to the account address (the tablet's route).
- **`link_device_email_consume`** [D+T] — Spend that code and link the device. A success naming no account (blank tenant or email) is refused as an internal error with nothing stored. On both shells the answered tenant id is trimmed, spelled as the store leg records the binding (`trimmed_identity_ref`, `foundation/src/identity.rs:73`; `link_device_email_consume`, `apps/desktop-tauri/src/commands/desktop_link.rs:151`, `apps/mobile-tauri/src/commands/desktop_link.rs:117`), so the wizard never provisions under the padded wire spelling.

- **`login_with_email_password`** [D+T] — Signs in with an email address and the account's password. A success carrying no session token is refused as an internal error, not reported as signed in.
- **`poll_device_pairing`** [D+T] — Polls an active device-code pairing session (ADR #56 §2.5). Poll is the credential-delivery door, so the tenant status is re-checked there, not only at claim: a tenant suspended between claim and poll is refused 403 ("this account is not active") and receives no sync-terminal secret, while the pairing session is left intact so a tenant reactivated inside the session TTL can still poll the same token. On both shells, attached is not enough: a `claimed` reply is answered only with a non-blank tenant id and an issued terminal credential with both non-blank halves (`judge_linked_terminal`, `foundation/src/sync_dto.rs:589`; `poll_device_pairing`, `apps/desktop-tauri/src/commands/desktop_link.rs:259`, `apps/mobile-tauri/src/commands/desktop_link.rs:266`), so a `claimed` reply missing its tenant, carrying `{issued:false, reason}` (terminal registration failed server-side), a missing half, or a blank half is malformed and refused as an internal error with nothing stored and the server-supplied reason never echoed. On both shells the claimed tenant id is answered trimmed, spelled as the store leg records the binding (`trimmed_identity`, `foundation/src/identity.rs:64`), so provisioning never receives the padded wire spelling; the claimed email is answered the same way — trimmed, with a blank-after-trim spelling answered as absent rather than as an account identity (`trimmed_identity` on `resp.email`, `apps/desktop-tauri/src/commands/desktop_link.rs:316`); the tablet applies the same trimming to both fields (`apps/mobile-tauri/src/commands/desktop_link.rs:266`); any poll status other than exactly `pending` or `claimed` (unknown, padded, or case-variant) is likewise refused without echoing the server-supplied status.
- **`request_email_login_code`** [D+T] — Emails a 6-digit sign-in code to an address (register-or-login).
- **`start_device_pairing`** [D+T] — Starts a device-code pairing session (ADR #56 §2.5). On both shells the minted session is shape-checked before it is rendered: `XXXX-XXXX` Crockford code, 64-hex poll token, an RFC 3339 expiry (believable against the shell's own clock on both shells: strictly in the future and no more than 15 minutes out — the 10-minute minted TTL plus 5 minutes of skew tolerance — so an already-expired or far-future stamp refuses instead of stranding the wizard), and a QR URL of exactly the minted shape — `https`, no credentials, port, or fragment, path `/pair`, host `kasir.mu`/`ozpos.my.id` or a subdomain, and that same code as the only query value, with whitespace/control characters refused outright (both shells judge it through the single `kasirmu_bridge::browser::pairing_qr_url_ok` gate; there is no per-shell copy); a malformed reply is refused as an internal error without echoing the server-supplied fields, rather than stranding the wizard on an unpollable token or a mismatched QR. The renderer-supplied device name is trimmed and sent only when it is non-blank, at most 64 characters, and control-free; a blank, control-carrying, or oversized name falls back to the shell default (`Desktop POS` / `Tablet POS`) instead of reaching the claim page as supplied, and pairing still starts either way.
- **`verify_email_login_code`** [D+T] — Spends an emailed sign-in code, returning the session it proved. A success carrying no session token is refused as an internal error, not reported as signed in.

### `commands::kds` (9)

KDS doors: `kds:view` gates the reads (queue/list/order/lines) and `kds:update` create-from-sale, status and line-item bumps, item replacement and chit printing — the grants are distinct (`kds:update` alone cannot read the queue or a ticket; `kds:view` alone cannot advance or print one), and a trashed or deactivated holder is refused `PermissionDenied` on read and write doors alike. Absence is answered per door, never as an existence oracle: `get_kds_order_scoped` answers `None` and `print_kds_chit_scoped` answers `false` (also `false` when no printer is registered) for an unknown, blank or other-instance id, while `update_kds_status_scoped` refuses `NotFound` for the same ids. Create-from-sale retry returns the existing ticket instead of duplicating it, and an invalid item replacement refuses `Validation` with nothing persisted. On desktop, a committed item replacement also refreshes the LAN reconnect snapshot with the replaced order re-read, like every other committed kitchen transition; a failed refresh keeps the previous snapshot and does not fail the command. A poisoned snapshot lock (a prior panic under the guard) does not wedge the cache: the LAN provider itself recovers a poisoned read guard and serves the last snapshot (warn-logged) rather than an empty queue, so a reconnecting peer is never told the queue is empty merely because the lock is poisoned; A scoped refresh recovers the poisoned read guard for its cache scan too, so foreign tickets are still classified and carried over rather than evicted unseen; the poison itself clears only when a snapshot writer (the setup rebuild or a successful scoped refresh) replaces the snapshot whole — a refused refresh keeps both the previous snapshot and the poison. A scoped refresh replaces only this session's own tickets: a cached ticket this session cannot see (another instance's target or another store's row) is carried over, so a peer for that instance/store reconnecting after a local transition is still served its ticket — unless it is implausible/ambiguous — including a second cached ticket, foreign or own, carrying the same id, whichever copy was scanned first — shares its id with a ticket in the scoped queue, or shares a line id with another cached or live ticket, in which case every copy drops. Only this session's own tickets leave by leaving the scoped queue; an unresolvable session preserves and reuses nothing — own and foreign cached tickets are indistinguishable without one, so every live order's lines and station routing are re-read live rather than lent from the cache. On both shells, the `bumped_by` stamp on order-ready and line-item-bumped events is the cached terminal identity normalised strict-control: a padded legacy provisioning row publishes trimmed (peers bind the claimed bumper exactly), and a blank or control-carrying cache publishes as absent rather than naming no bound terminal; the event publishes either way (the tablet line-bump frame still needs its resolved sale, below). On the tablet, the carried identities on KDS uplink frames are normalised strict-control like the bumper: a ready/recall frame publishes its ticket and sale ids trimmed, and a blank or control-carrying one publishes nothing; a committed line-item bump likewise publishes only when the parent ticket resolves to a usable sale id and the carried ticket/line pair is usable (padded spellings trimmed) — an unresolved parent, or a blank/garbled sale, ticket, or line identity, publishes nothing, so peers never receive a frame they cannot match or attribute, while the command itself still reports the update (`apps/mobile-tauri/src/lan_uplink.rs:39,90`). On the desktop, the same rule governs every published KDS frame: ready/recall, placed, and line-bumped frames publish their carried ticket, sale, station, and line identities trimmed strict-control — placed frames also the optional store id and each line's id, parent ticket, and SKU — and a blank or control-carrying identity, or a placed line naming another ticket after trimming, publishes nothing (warn-logged) while the command still reports success; a malformed station refuses the frame whole rather than being dropped, which would widen a routed ticket to broadcast, and so does a failed station read on any of the three frame types — empty stations is the broadcast spelling, so only a successful read returning no stations publishes as broadcast, while a read failure publishes nothing (warn-logged) and the local transition still succeeds. A placed frame additionally refuses every shape peer ingest refuses whole — no lines (a failed line read included), a line quantity under 1 or quantities summing past `i64`, one line id or position carried twice, a negative line position, a non-positive display number, or an unbelievable line stamp — instead of reporting success for a ticket that never lands on peers; believable line stamps publish in canonical spelling. An absent store id stays absent where a present-but-blank one refuses (`carried_identity`/`carried_stations`/`kds_status_event`/`kds_placed_event`/`kds_line_bumped_event`, `apps/desktop-tauri/src/commands/kds.rs:88,100,119,163,224`). An absent bumper does not block the frame. On the tablet, `create_kds_order_from_sale_scoped` refuses a blank or whitespace-only session token as `InvalidSession` and a blank or whitespace-only sale id as `NotFound`, writing no ticket either way; a retail-only sale (no restaurant items) returns an empty list, writes no ticket, and stays empty on retry. Tickets actually created announce `kds:orders-changed` with a null payload; an empty result announces nothing. A blank, padded, whitespace/control-bearing runtime target refuses create-from-sale whole as `Validation` on `target_instance_id` before any ticket is written; runtime-plan target/hardware selection silently drops such targets like missing/non-string ones, so a paid sale never fires at a display/printer that cannot exist.
 Replicated recalls (`KdsOrderRecalled`) apply only for target status `preparing` or `pending` on both shells; any other `recall_to` (`ready`, `served`, `cancelled`, or unknown) is refused whole with a warning and moves nothing. On the desktop, a replicated recall whose `occurred_at` is unbelievable — unparseable or padded, before the 2000-01-01 stamp floor, or more than 24 hours ahead of this clock — is likewise refused whole with a warning and moves and announces nothing; a believable stamp reaches the core stale-recall guard in canonical UTC spelling. The tablet recall arm applies no stamp bound yet. Ticket line positions are producer-assigned, 0-based and unique (gaps are legal): a ticket carrying a negative or duplicate `line_position` is implausible — desktop snapshot writers keep the previous snapshot rather than publish it, and tablet ingest/discovery refuses such a ticket whole. Tablet ingest likewise refuses a placed ticket whole when its `occurred_at` is unbelievable — unparseable or padded, before the 2000-01-01 stamp floor, or more than 24 hours ahead of this clock — and stores a believable stamp as `received_at` in canonical UTC spelling, never the offset spelling the wire used; such a ticket announces nothing: the placed announcement is gated on the ticket actually landing, not on plausibility alone. Tablet ingest and discovery likewise refuse a ticket whole when any line stamp is unbelievable — `created_at` must bound like a header stamp, and a present non-blank `started_at`/`ready_at`/`served_at` must bound, a blank one being the legacy spelling of absent — and believable line stamps land in canonical UTC spelling; a placed ticket refused for unbelievable line stamps likewise announces nothing, as does a plausible ticket refused for a line resident on another ticket or lost to a store failure at ingest (`apply_placed`, `apps/mobile-tauri/src/kds_ticket.rs:125`; `KdsEventOutcome::with_landed`, `apps/mobile-tauri/src/lan_kds.rs:120`). Discovery applies the same judgement to the header stamps (`received_at` required, progress stamps blank-or-believable), refusing that ticket whole while unambiguous tickets in the snapshot still ingest, and a snapshot in which no ticket landed — every ticket refused (unbelievable stamps, duplicated, board-resident line) or lost at ingest — announces nothing (`apply_discovered_queue`, `apps/mobile-tauri/src/kds_ticket.rs:325`). One exception: in the desktop queue-cache refresh (`refresh_kds_queue_cache`), an implausible *cached* ticket for an unchanged order is treated as a cache miss and re-read live, so a poisoned cache entry heals instead of refusing every later refresh; only an implausible live read keeps the previous snapshot. The desktop snapshot gate (`kds_snapshot_ticket_plausible`) applies the same whole-ticket refusal to every other shape the peer rejects on discovery: non-positive `item_count` or `display_number`, negative `prep_time_seconds`, header/line status outside the kitchen vocabulary, a line naming a different parent ticket, line quantities below 1 or summing past `i64`, and believable header stamps (`received_at` required, progress stamps blank-or-believable, same floor and 24-hour tolerance). The gate does not judge line stamps, so a snapshot ticket with an unbelievable line stamp can still publish and be refused whole by the peer on discovery. On the desktop, a replicated KDS frame whose identity — the (ticket, line) pair for a bump, the ticket id for a ready or recall — is held by more than one readable open store is likewise refused whole: neither copy moves and nothing is announced (warn-logged), because the frame names no store; a uniquely held identity applies to its holder only and an unreadable store withholds only itself.

- **`create_kds_order_from_sale_scoped`** [D+T] — Create KDS orders in the store resolved from a session token. ADR #7.
- **`get_kds_order_lines_scoped`** [D+T] — Get all line items for a KDS order (scoped — ADR #7).
- **`get_kds_order_scoped`** [D+T] — Get a KDS order from the store resolved from a session token. ADR #7.
- **`get_kds_queue_scoped`** [D+T] — Get the kitchen queue for the store resolved from a session token. ADR #7.
- **`list_kds_orders_scoped`** [D+T] — List KDS orders for the store resolved from a session token. ADR #7.
- **`print_kds_chit_scoped`** [D+T] — Print a kitchen chit for a specific KDS order by ID (scoped — ADR #7).
- **`update_kds_line_item_status_scoped`** [D+T] — Update the status of a single KDS line item in the store resolved from a session token. ADR #7.
- **`update_kds_order_items_scoped`** [D+T] — Update the items on a KDS order in the store resolved from a session token. ADR #7.
- **`update_kds_status_scoped`** [D+T] — Update a KDS order's status in the store resolved from a session token. ADR #7.

### `commands::kds_device` (6)

KDS-device doors: `kds:view` gates list/get, `kds:update` register/status/deactivate/ack; ack returns `false` (not an error) when another device already acked or the ticket is unknown; deactivate is a soft-delete.

- **`ack_kds_order_scoped`** [D] — Acknowledge a KDS order — the device accepted the ticket and started
- **`deactivate_kds_device_scoped`** [D] — Deactivate a KDS device (soft-delete).
- **`get_kds_device_scoped`** [D] — Get a single KDS device by ID.
- **`list_kds_devices_scoped`** [D+T] — List all KDS devices for the Restaurant POS bound to the current session.
- **`register_kds_device_scoped`** [D+T] — Register a new KDS device bound to a Restaurant POS.
- **`update_kds_device_status_scoped`** [D] — Update a KDS device's connection status.

### `commands::kds_routing` (3)

- **`resolve_kds_targets_scoped`** [D] — Resolve which KDS device IDs should receive an order. Requires `kds:view`; an order with no target devices answers an empty list, an unknown ticket refuses `Invalid` ("KDS order not found"). Device ids are returned sorted.
- **`get_kds_routing_rules_scoped`** [D+T] — List the KDS routing rules of the session's restaurant, highest priority first (lower number wins). Requires `kds:view`.
- **`save_kds_routing_rules_scoped`** [D+T] — Replace the complete KDS routing rule set of the session's restaurant. Requires `kds:update`; the submitted list is the new truth, so an empty list clears the scope. A padded/control-bearing matcher value or target station refuses `Validation` naming the field (interior whitespace is legitimate); nothing is saved.

### `commands::lan_peers` (3)

- **`approve_lan_peer_scoped`** [D] — Approve one pending LAN peer into the pin list (takes effect on the next desktop start; settings:edit).
- **`list_pending_lan_peers_scoped`** [D] — List LAN peers pending pin approval, expired entries pruned (settings:edit).
- **`reject_lan_peer_scoped`** [D] — Reject one pending LAN peer, dropping its enrolment entry (settings:edit).

### `commands::ledger` (14)

General ledger for the session store, both shells. Reads require
`settings:read`, edits `settings:edit`; the store is resolved from the
session token (ADR #7) and the tenant is the store's `default` tenant for
accounts, mappings, statements, periods and the journal list; journal detail and
reversal resolve by journal id within the session store.
Accounts, mappings and statements are in the store's configured default
currency (IDR when unset; an empty configured currency refuses `Invalid`).
There is no local-API/HTTP surface for these commands. Posting is gated per mapping (first-run provisioning seeds the mappings active, so a newly provisioned store posts by default; an existing install posts only once the relevant mapping is enabled): an active revenue mapping posts sale journals (tender then
fail-closed), both `expense` and `cash` mappings active post cash-payout
journals (either alone posts nothing, no refusal), and an active
`receivable`/`payable` control mapping posts settlement journals (tender
then fail-closed, rolling the settlement back). With sale posting on, an
active `cogs`+`inventory` pair adds the cost pair (exactly one active
refuses and rolls the sale back) and an active `tax` mapping splits
recorded tax out of the revenue credit; without a `tax` mapping revenue
is credited gross.

- **`list_ledger_accounts_scoped`** [D+T] — List the chart of accounts for the store currency. Requires `settings:read`.
- **`seed_ledger_chart_scoped`** [D+T] — Seed the standard chart of accounts; idempotent, existing accounts are preserved, returns the number created by this call. Requires `settings:edit`.
- **`list_ledger_mappings_scoped`** [D+T] — List posting mappings for the store currency, inactive included. Requires `settings:read`.
- **`upsert_ledger_mapping_scoped`** [D+T] — Create or replace one posting mapping (`purpose`: `revenue`, `returns`, `tender`, `expense`, `cash`, `receivable`, `payable`, `cogs`, `inventory`, or `tax`; `method` required for `tender` and refused otherwise; unknown purposes refuse `Invalid`). The mapping is written active, so upserting a disabled mapping re-enables it. Requires `settings:edit`.
- **`set_ledger_mapping_active_scoped`** [D+T] — Enable or disable one posting mapping; returns `false` when no such mapping exists. Requires `settings:edit`.
- **`get_ledger_trial_balance_scoped`** [D+T] — Debit and credit totals per account, all posted journals, minor units. Requires `settings:read`.
- **`get_ledger_income_statement_scoped`** [D+T] — Income statement for an inclusive `YYYY-MM-DD` period, interpreted as UTC days; an end before the start refuses `Invalid`. Requires `settings:read`.
- **`get_ledger_balance_sheet_scoped`** [D+T] — Balance sheet as of the end of an inclusive `YYYY-MM-DD` date (UTC). Requires `settings:read`.
- **`list_ledger_journals_scoped`** [D+T] — List committed journal headers for the store currency, oldest first (`posted_at`, then id); `limit` defaults to 50 and is clamped to 1–200, `offset` defaults to 0. Requires `settings:read`.
- **`get_ledger_journal_scoped`** [D+T] — Load one committed journal with its lines (account code/name, debit/credit, minor units) in posting order; an unknown id returns `null`. Requires `settings:read`.
- **`reverse_ledger_journal_scoped`** [D+T] — Post the mirrored reversal journal for one journal (original untouched; optional `reason` trimmed and appended to the reversal description). Returns `false` when already reversed, so a retry is idempotent; reversing a reversal or an unknown id refuses `Invalid`. Requires `settings:edit`.
- **`list_ledger_periods_scoped`** [D+T] — List accounting-period windows for the store currency, open and closed, newest start first (`id`, inclusive `startsOn`/`endsOn` as `YYYY-MM-DD`, `closedAt`/`closedBy` null while open). Requires `settings:read`.
- **`close_ledger_period_scoped`** [D+T] — Close the inclusive `startsOn`–`endsOn` accounting period against new postings (posting date is today, UTC; an invalid or reversed range refuses `Invalid`); re-closing the same start updates the window, and the closing operator is recorded. Requires `settings:edit`.
- **`reopen_ledger_period_scoped`** [D+T] — Reopen the closed period identified by exact `startsOn`; returns `false` when it was already open or absent. Requires `settings:edit`.

### `commands::legal_entities` (4)

> Added 08-09-26. Every command in this module was registered and
> undocumented; these summaries are the commands own /// lines, and the
> parameter lists are in the module source.

A legal entity is the contracting body an organization registers; tenants hang off it.

- **`create_legal_entity_scoped`** [D+T] — Create a Legal Entity for the authenticated Organization/Tenant.
- **`get_legal_entity_scoped`** [D+T] — Get one Legal Entity for the authenticated Organization/Tenant.
- **`list_legal_entities_scoped`** [D+T] — List Legal Entities for the authenticated Organization/Tenant.
- **`update_legal_entity_scoped`** [D+T] — Update a Legal Entity for the authenticated Organization/Tenant.

### `commands::license` (12)

- **`activate_license`** [D] — Activates a license key for the given email, phone, and machine ID. Inexact minted identities (machine, trial vertical, bundle, fingerprint) are refused locally before seal or server access. A signed payload naming a different tenant than the response tenant being bound, or an unparseable payload, refuses `InvalidSubscriptionSignature` before anything is stored.
- **`check_license_status_scoped`** [D+T] — Checks the license status against the PocketBase license server (session-scoped). Requires `settings:read`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before the stored api_key is sent, the verdict cache written, or any session dropped — session revalidation is windowed, so the door re-reads the live account directly. Grace-deadline arithmetic saturates at chrono's representable bounds, so a max-adjacent expiry stays within its grace window instead of panicking the verdict. On a 401 (revoked/suspended tenant) the signed CRL is still fetched and applied before the error returns.
- **`get_hardware_fingerprint`** [D] — Retrieves the device-level hardware fingerprint (SPEC-2026-TRIAL-LOCK).
- **`get_hardware_fingerprint_scoped`** [D] — Session-scoped variant of [`get_hardware_fingerprint`].
- **`get_license_status`** [D+T] — Analyzes the local license state and returns a comprehensive status response. Malformed expiry and unknown/verdict statuses fail closed as inactive; debug builds forgive only a plain date lapse.
- **`get_license_status_scoped`** [D] — Session-scoped variant of [`get_license_status`].
- **`get_machine_id`** [D] — Retrieves the unique hardware identifier for this installation.
- **`get_machine_id_scoped`** [D] — Session-scoped variant of [`get_machine_id`].
- **`pause_subscription_scoped`** [D] — Pause the current subscription for 1–3 months (session-scoped). The server verdict persists locally, so local entitlement doors stop granting immediately.
- **`renew_license_scoped`** [D] — Renew an existing license subscription with a new license key (session-scoped). Blank tenant means unactivated and empty machine ID remains undecidable; other inexact stored identities refuse, and only an exact tenant in the renewed payload overwrites the stored tenant. A trial key is refused server-side (403) and never renews. A signed payload naming a different tenant than the request tenant, or an unparseable payload, refuses `InvalidSubscriptionSignature` before anything is stored.
- **`resume_subscription_scoped`** [D] — Resume a paused subscription (session-scoped).
- **`test_auth_connection`** [D] — Ping the license server's `/api/health` endpoint to verify reachability.


### `commands::local_api` (10)

> Added 08-09-26. Every command in this module was registered and
> undocumented; these summaries are the commands own /// lines, and the
> parameter lists are in the module source.

The loopback HTTP API. Desktop-only: there is no tablet handler for any of these. The mutating doors (`local_api_set_enabled_scoped`, `local_api_set_port_scoped`, `local_api_set_store_scoped`, `local_api_rotate_secret_scoped`, `local_api_mint_token_scoped`, `local_api_create_key_scoped`, `local_api_revoke_key_scoped`, `local_api_revoke_all_keys_scoped`) require `settings:edit` and are refused before any mutation or path resolution; `local_api_status_scoped` and `local_api_list_keys_scoped` require `settings:read`. Status, lifecycle (enable/port/store/rotate) and mint doors are additionally branch-scoped against the served store (the running handle's store, else the persisted selection), so a branch-scoped holder cannot read status for, drive, or credential another branch's API; the key doors are branch-scoped against the key's bound store, so a branch operator cannot enumerate or revoke another branch's keys. Empty means primary only for a caller-supplied store target; a blank or padded bound store read off a stored key row names no branch, so a branch-scoped holder is refused while a global/legacy unrestricted holder can still revoke the corrupt row. The served store is likewise authorized verbatim, never trimmed: it is stored/resolved, not caller-supplied, so a padded served (primary) id names no branch — a branch-scoped holder is refused on the status, lifecycle and mint doors while an unrestricted holder still reads it — matching the LAN doors; only a caller-supplied target (the store switch, key creation) is trimmed, with empty meaning primary. The status, lifecycle and mint doors take the lifecycle op lock before that gate, so a store switch landing while a door waits cannot leave it authorised against the previous branch. The op lock does not exclude a primary reassignment (the locations door takes no lifecycle op lock), so the two doors that re-resolve the primary when they act re-check it against the gate: an empty `local_api_set_store_scoped` reset and a stopped `local_api_set_enabled_scoped` enable refuse `PermissionDenied` whole if the resolved target/served store moved after the gate — the reset persists no selection, the enable starts nothing and persists no enabled intent, and a retry is judged against the new primary. Disable and already-running enable start nothing and need no such binding. The image directory the server may serve/write (`app_cache_dir()/images`) is resolved once at startup and carried on `AppState` with its refusal reason; an unresolvable or non-absolute cache dir surfaces that reason verbatim from the toggle doors, after the permission gate, and takes a restart to re-resolve.

- **`local_api_create_key_scoped`** [D] — Create a named API key (ADR-87 D4) bound to one store: exactly one of a preset (the seven in EXTENDING §5.1) or explicit permissions from the mint allowlist — both or neither refuses `Invalid`, so no scopeless key exists. Expiry defaults to 365 days; a chosen lifetime is 1–3650 days and never-expire is the explicit opt-out. The plaintext is shown once in the result (never logged or stored; only its SHA-256 is kept) and the create is audit-fail-closed: if the audit row cannot be written, a compensating revoke is attempted and its outcome reported honestly — the error says the key was revoked, was already gone, or, if the revoke also fails, names the key id and warns it may still be live and must be revoked manually; the plaintext is never returned on this path.
- **`local_api_list_keys_scoped`** [D] — List a store's named API keys (metadata only — no plaintext, no hash).
- **`local_api_mint_token_scoped`** [D] — Mint a script API token signed with the per-install secret (expiry clamped to at most 24 hours; a named API key is the long-lived credential). Scope is a preset xor `full_access: true`; omitting both mints the `dashboard` preset (legacy full access is explicit opt-in only), and an unknown preset or a conflicting combination refuses `Invalid` naming the accepted presets. Minting is additionally branch-gated against the store the local API serves (the running server's store, or the persisted selection when stopped), not only the session store: a branch-scoped `settings:edit` holder cannot mint a token for another branch's served store. The token itself carries no store binding; the gate judges the served store at mint time, and rotating the install secret revokes outstanding tokens.
- **`local_api_rotate_secret_scoped`** [D] — Rotate the per-install signing secret. When the server is running, the restart inputs (persisted port, served store) are proven resolvable first, so a rotation whose restart cannot succeed is refused with the persisted secret and running server untouched; a stopped server rotates without that preflight. Rotation also revokes every live named API key (ADR-87 D5) in the same transaction as the secret write; the result returns the revoked-key count (`revokedApiKeys`), which the Settings panel reports. If the restart still fails after the preflight (bind race), the previous secret is restored and the old server restarted, but the key revocations stand — re-minting is the remedy; if restoring the previous secret also fails, the rotated secret stands persisted and the server is restarted serving it, still reporting the failure. On success every previously minted token stops validating immediately, every named API key is revoked, the operator `X-Admin-Key` changes with it, and a running server restarts on the same port with the new secret. A running LAN listener (ADR-88) restarts onto the new secret too, even when loopback is stopped; if that restart fails the rotation stands, LAN is stopped with its last error set, and the failure is reported rather than leaving LAN serving stale state.
- **`local_api_revoke_all_keys_scoped`** [D] — Revoke every live named API key bound to one store; returns how many were revoked and audits the count. Revoke is never blocked by an audit failure.
- **`local_api_revoke_key_scoped`** [D] — Revoke one named API key; idempotent, answering `true` only on the live→revoked transition.
- **`local_api_set_enabled_scoped`** [D] — Enable or disable the local API server (persisted across restarts). Enabling binds `127.0.0.1:<port>` against the persisted store selection's database (the primary store when no valid selection is persisted); a port conflict returns an error and leaves the setting off. That includes an inherited collision: if the persisted loopback port is 9180 (the terminal channel) or the configured LAN API port (reserved even while LAN is disabled) — persisted before the set-port refusal existed, or restored from an older backup — enabling refuses `Invalid` naming the remedy (choose another loopback port, or change the LAN port in Settings first) before binding, and the enabled intent is not persisted. Enabling while already running likewise refuses over a colliding persisted port, leaving the running server untouched, rather than persisting an intent the next boot would strand. Boot auto-start applies the same refusal: it does not bind, logs the refusal, and leaves the enabled intent persisted (status reads enabled, not running) until the port is changed. Explicit-port restarts (port/store/secret rotation) are exempt — the set-port door already validated its port, and a restart onto the serving port must not be refused out from under a running server. A failure to persist the enabled intent likewise leaves the prior state intact in both directions: a failed disable keeps the server up and enabled (persist precedes stop), and a failed enable stops what it just started. Loopback-only by design.
- **`local_api_set_port_scoped`** [D] — Change the listen port. Port 9180 (the terminal channel, always running) and the configured LAN API port (default 3100, reserved even while LAN is disabled) are refused `Invalid` before anything persists and before the serving-port no-op below — so a legacy server already serving either cannot re-save that same port; choose another loopback port, or change the LAN port in Settings first. A refusal leaves the running server and persisted port untouched. Setting the port the server already serves only re-persists it and reports status — no restart, so in-flight clients survive a no-change save. Otherwise, when the server is running, the restart inputs (persisted port, served store) are proven resolvable first, so a change whose restart cannot succeed is refused with the persisted port and running server untouched; a restart that still fails after the preflight returns an error and rolls back to the previous port with the old server restored, so a taken port never kills a working API; if restoring the previous port also fails, the new port stands persisted while the server is restarted on the previous port, still reporting the failure. When stopped, the new port is simply persisted for the next enable/boot.
- **`local_api_set_store_scoped`** [D] — Choose which store the local API serves. Empty string resets to the primary store. Setting the store the server already serves only re-persists it and reports status — no restart, so in-flight clients survive a no-change save (keyed on the serving store, not the persisted selection, so a persisted-but-not-serving store still restarts). Otherwise, the target store's database is proven openable before anything is persisted or restarted, so an unopenable store is refused with the working server and persisted setting untouched, and a running server restarts against the new target; if that restart still fails after the preflight (bind race), the exact previous selection is restored verbatim and the old server restarted, so boot auto-start never retries the new store against a dead port; if restoring the previous selection also fails, the new selection stands persisted and the server is restarted serving it, still reporting the failure. A running LAN listener restarts onto the new store too, even when loopback is stopped (skipped when LAN already serves the target); if that restart fails the switch stands, LAN is stopped with its last error set, and the failure is reported.
- **`local_api_status_scoped`** [D] — Report whether the local API is enabled/running and on which port. `enabled`/`port` are the persisted intent/configuration; `store_id` is the store actually served while running (which may have diverged from the persisted selection), falling back to the persisted selection when stopped — what the next enable/boot will serve. A denied or failed status read renders in Settings as unavailable with retry (controls disabled, stale snapshot hidden, backend message never rendered), never as stopped.

### `commands::local_api_lan` (4)

LAN mode (ADR-88), desktop-only IPC: status requires `settings:read`, the three mutations `settings:edit`, all branch-scoped against the served store (authorized verbatim, as above). The three mutations take the lifecycle op lock before the gate, as on the loopback doors, so a queued store switch cannot move the served branch between gate and act. Enabling refuses on Free/lapsed naming the paid-plan remedy (Plus read-only, Pro+ write, enforced per request by the mount); disabling or saving disabled is never tier-gated. Boot auto-starts LAN independent of the loopback toggle; failures surface as status `last_error` and never block boot. Integrator contract: EXTENDING §7.8.

- **`local_api_lan_status_scoped`** [D] — Persisted intent (LAN and discovery), running state, discovery advertising state/error, bind/port, suggested bind (never auto-adopted), fingerprint/cert expiry (a status read never generates an identity), last start error, tier state/refusal. A denied or failed status read renders in Settings as unavailable with retry (controls, fingerprint and exported PEM hidden, backend message never rendered), never as the last snapshot.
- **`local_api_lan_update_config_scoped`** [D] — Save `{enabled, bind, port, discoveryEnabled}`: shape, then tier, then bind-test, validated before anything persists; starts/stops/restarts LAN only, rolling back to the previous listener on restart failure. `discoveryEnabled: null` keeps the persisted discovery toggle, which is independent of `enabled` (ADR-88 D8); a save naming the running bind and port — compared as a parsed IP address, so any valid spelling of the same IPv6 ULA counts — shape- and tier-checks only, with no bind test against its own listener; it persists the entered spelling and reconciles the advertiser/discovery toggle without restarting the listener, and a discovery-only save never starts the listener. Disabling emits `lan_disabled`; a persisted discovery toggle change emits `discovery_toggled`.
- **`local_api_lan_rotate_identity_scoped`** [D] — Rotate the TLS identity; restarts LAN if running with rollback to the previous certificate/listener. Emits `cert_rotated`.
- **`local_api_lan_export_cert_scoped`** [D] — Export anchor cert PEM + anchor fingerprint for pairing (the leaf carrying the SANs is presented by the listener, never exported); generates an identity only when a valid bind is stored; a corrupt identity refuses naming rotation.

### `commands::local_api_webhooks` (9)

Outbound webhook endpoint registry (ADR-89), desktop-only and IPC-only: there is no tablet or HTTP door, so an API key cannot register a receiver. `local_api_list_webhooks_scoped` and `local_api_list_webhook_deliveries_scoped` require `settings:read`; the other seven require `settings:edit`; all are additionally branch-scoped against the endpoint's bound store (permission checked before existence; empty means primary only for a caller-supplied store target on create/list — a blank or padded bound store read off a stored endpoint row names no branch, so a branch-scoped holder is refused with the not-found shape and the requeue scan skips it, while a global/legacy unrestricted holder can still clean up the corrupt row). An unknown endpoint id and another branch's id answer the same `Invalid` not-found shape — only a branch refusal is masked that way; an internal authorization failure surfaces as itself, never as not-found. Subscribable event types are `sale.completed`, `sale.voided`, `refund.created`, `stock.changed`, `stock.low`, `product.updated` and `product.deleted` (EXTENDING section 7.7 is the receiver contract); `ping` is a test action, not a subscription. Create registers the endpoint active under the tier cap (Pro 5, Premium/Enterprise 20 active endpoints per store; below Pro refuses fail-closed) and returns the `whsec_` signing secret exactly once — lists carry endpoint metadata including the full destination `url` and `secretPrefix` handle for the edit form, never the secret or its ciphertext; both fields redact in Debug output and must never be logged or audited whole. Update revalidates the destination and leaves the active flag and secret untouched; enabling consults the tier cap, disabling parks the endpoint with an optional reason; rotate returns a new secret once and the old secret verifies nothing from that moment; delete cancels pending deliveries in the bound store and answers the not-found shape for unknown/other-branch ids rather than `false`; ping delivers a real signed `ping` event through the delivery engine; the delivery log is newest-first with a clamped limit (default 50, 1..=200) and host-only rows; delivery rows are likewise judged by their endpoint's bound store, not merely by the store database holding the row — a row naming another store's endpoint is hidden from the log (the door fetches the 200-row maximum, filters, then truncates to the caller's limit, so foreign rows cannot crowd own rows out of the limit), while an orphaned row whose endpoint was deleted stays visible, since delete retains dead letters for the log; requeue resets a dead letter into a fresh 7-day window and refuses non-dead-letter rows by name; a delivery whose endpoint is bound to a different store than the database holding the row, or whose endpoint no longer exists, refuses pre-mutation in the not-found shape (`webhook delivery not found`), so a deleted endpoint's retained dead letter is visible in the log but cannot be requeued; it scans every store the session may edit (another branch's store is skipped, an internal authorization failure aborts the door), and answers not-found only when every entitled store could be opened — if an entitled store database is unavailable and the delivery is not found in the stores that opened, it answers `Internal` (`webhook delivery lookup incomplete: N store database(s) unavailable`) instead. The delivery daemon drains on boot and polls every 15 s, pausing only when the licence verdict has lapsed past grace into read-only. Create, update and enable fail closed on audit failure — the created endpoint is deleted, the prior row restored, or the endpoint re-parked, and if that compensating delete/restore/re-park itself fails (or the created endpoint is already gone) the `Internal` error says so instead of claiming the compensation happened, so a failed compensation can leave the endpoint registered or active and must be checked; disable, delete, rotate, ping and requeue audit best-effort. Own listener ports (configured and running loopback + LAN ports, plus the terminal channel's 9180) are refused as destinations.

- **`local_api_create_webhook_scoped`** [D] — Register an endpoint active under the tier cap; returns the signing secret once.
- **`local_api_list_webhooks_scoped`** [D] — List a store's endpoints (metadata incl. url/secretPrefix, never the secret).
- **`local_api_update_webhook_scoped`** [D] — Update destination/events; active flag and secret untouched.
- **`local_api_set_webhook_active_scoped`** [D] — Enable (tier-cap gated) or park an endpoint with an optional reason.
- **`local_api_rotate_webhook_secret_scoped`** [D] — Rotate the signing secret; the new secret is shown once.
- **`local_api_delete_webhook_scoped`** [D] — Delete an endpoint; unknown/other-branch ids answer the not-found shape.
- **`local_api_ping_webhook_scoped`** [D] — Real signed `ping` delivery through the engine; `delivered` true on a 2xx with empty `reason`, otherwise a stable failure code.
- **`local_api_list_webhook_deliveries_scoped`** [D] — Delivery log for one store (optional endpoint filter), newest first, limit clamped 1..=200; rows naming another store's endpoint are hidden, orphaned rows (endpoint deleted) stay; rows carry no secret or URL query.
- **`local_api_requeue_webhook_delivery_scoped`** [D] — Requeue a dead-lettered delivery (attempts reset, fresh 7-day window, audited); other statuses refuse by name; a delivery whose endpoint is bound to another store or deleted refuses pre-mutation as not-found; unknown/other-branch ids answer not-found only when every entitled store database could be opened, otherwise `Internal` lookup-incomplete.

### `commands::local_payment` (6)

Regional slice 6 — the payment rails a location accepts, as one read and one whole-list write, plus gateway configuration.

- **`delete_payment_gateway_scoped`** [D+T] — Delete a payment gateway configuration for the session's store.
- **`get_local_payment_methods_scoped`** [D+T] — Read the effective payment-rail surface for one location of the session's store.
- **`get_payment_gateway_config_scoped`** [D+T] — Read a single payment gateway configuration for the session's store.
- **`list_payment_gateways_scoped`** [D+T] — List all payment gateway configurations for the session's store.
- **`set_local_payment_methods_scoped`** [D+T] — Replace the location's rail list (the card's whole-list write) and return the freshly effective set. Requires `settings:edit` plus the ADR #47 location-resource check on both shells: a location-scoped assignment cannot replace a sibling location's rails.
- **`set_payment_gateway_config_scoped`** [D+T] — Upsert a payment gateway configuration for the session's store. A `config_json` carrying a repeated object key at any depth — nested objects and unicode-escaped spellings included — is refused `Validation` on `config_json` naming the key, before anything is sealed or written, since last-wins parsing would validate a different environment/credential than a first-wins reader sees; the same key name in different objects stays legal.

### `commands::loyalty` (8)

- **`earn_loyalty_points_scoped`** [D+T] — Awards loyalty points in the store resolved by the active session.
- **`get_loyalty_account_scoped`** [D+T] — Retrieves a loyalty account from the store resolved by the active session.
- **`get_or_create_loyalty_account_scoped`** [D+T] — Retrieves or creates a loyalty account in the active store. A blank or missing customer answers `NotFound`; an erased customer is refused `Validation` on `customer_id` whether or not an account already exists (see the identity paragraph above).
- **`get_points_value_scoped`** [D+T] — Converts loyalty points into minor currency units in the active store.
- **`list_loyalty_accounts_scoped`** [D+T] — Lists loyalty accounts from the store resolved by the active session.
- **`list_loyalty_tiers_scoped`** [D+T] — Lists loyalty tiers from the store resolved by the active session.
- **`redeem_loyalty_points_scoped`** [D+T] — Redeems loyalty points in the store resolved by the active session. An erased customer is refused `Validation` on `customer_id`, including an idempotent replay of a pre-erasure redemption.
- **`update_loyalty_tier_scoped`** [D+T] — Updates a loyalty tier in the store resolved by the active session.


### `commands::memo` (7)

The desktop expiry daemon pushes the complete memo state to the cloud each tick; an acknowledgement carrying a negative `upserted` or `deleted` count is garbled — no producer mints one — and counts as a failed push retried next tick (the snapshot push is idempotent), never as a wrapped or empty success.

> Added 08-09-26. Every command in this module was registered and
> undocumented; these summaries are the commands own /// lines, and the
> parameter lists are in the module source.

The terminal memo board. Authoring and publishing are desktop-side; acknowledgement is per-terminal, so the read and ack commands are in both shells.

- **`acknowledge_memo_scoped`** [D+T] — Acknowledge a memo on the caller's terminal. Authenticated-only, but the holder must be live: a missing, deactivated, or trashed (`deleted_at` set) account is refused `InvalidSession` before any cloud contact or write — session revalidation is windowed, so the door re-reads the live roster directly; no permission gate applies. On the tablet, a `memo_id` that is not a single path segment (non-empty, ASCII alphanumerics, `-`, `_`) is refused `Invalid` before any cloud contact, since the id is interpolated into the cloud ack path; the desktop ack is local-only and takes no such check.
- **`create_memo_scoped`** [D] — Create a memo draft as the authenticated author. Requires `memo:write`.
- **`list_active_memos_scoped`** [D+T] — List the memos the caller's terminal should display, newest tier-stacked, plus the server-issued display cadence. Authenticated-only: the recipient set is already terminal-scoped. The holder must be live: a missing, deactivated, or trashed (`deleted_at` set) account is refused `InvalidSession` before any cloud contact or read — session revalidation is windowed, so the door re-reads the live roster directly; no permission gate applies.
- **`list_authored_memos_scoped`** [D] — List every memo authored by the session user, newest first — the management read behind the authoring screen. Requires `memo:write`.
- **`publish_memo_scoped`** [D] — Publish a draft memo. Requires `memo:write`.
- **`revise_memo_scoped`** [D] — Revise an existing memo with new title and body. Requires `memo:write`.
- **`stop_memo_scoped`** [D] — Early-stop a published memo (`published → stopped`): it leaves every display surface immediately and `stopped_by` records who ended it. The author may always stop it; anyone else must hold `memo:stop`. Either way the holder must be live — a trashed or deactivated caller account is refused `InvalidSession` before the author/permission gate.

### `commands::offline` (9)

- **`delete_offline_item_scoped`** [D+T] — Delete a processed offline queue item (scoped).
- **`enqueue_offline_scoped`** [D+T] — Enqueue a transaction for later sync (scoped). The stored payload is canonicalised (`validate_offline_enqueue`): object keys sorted recursively, array order preserved, and numbers in one spelling per value — integral floats fold to the integer they equal (`50.0`, `1e2`, `-0.0` → `50`, `100`, `0`, exactness-checked both ways so a large integer and its nearest float stay distinct), so a respelled rebuild dedups against the pending row instead of queueing the same effect twice. Pinned by `enqueue_dedup_matches_respelled_numbers`.
- **`list_all_offline_scoped`** [D+T] — List all offline queue items (scoped).
- **`list_pending_offline_scoped`** [D+T] — List all pending (unsynced) offline queue items (scoped).
- **`list_remote_failures_scoped`** [D+T] — List retained remote-application failures (scoped). The door gate re-reads the live roster: a holder trashed or deactivated after login is refused despite a live session, since the rows carry retained payloads.
- **`offline_queue_status_summary_scoped`** [D+T] — Get a summary of the offline queue status (scoped). Requires any one of `sales:process`, `settings:read`, or `sync:manage` on both shells (StatusBar badge, settings screens and queue operators respectively; every preset holds at least one); the count/summary reads carry no payloads, so they are not `sync:manage`-only like the payload-bearing list doors.
- **`pending_offline_count_scoped`** [D+T] — Get the count of pending offline items (scoped). Same any-of gate as the summary read.
- **`requeue_remote_failure_scoped`** [D+T] — Requeue a dead-lettered remote item (scoped).
- **`retry_offline_sync_scoped`** [D+T] — Attempt to sync all pending offline items (scoped). A stored sync URL the enabled-target validator would refuse (embedded credentials, query, fragment, non-http(s), or no host) reads as not configured: the door refuses `Invalid` ("Sync is not configured or disabled — items remain pending") with no egress and no credential presented, and the items stay pending.


### `commands::payables` (4)

> Added 08-09-26. Every command in this module was registered and
> undocumented; these summaries are the commands own /// lines, and the
> parameter lists are in the module source.

Supplier debts raised outside a purchase order. Desktop-only for now.

- **`create_payable_scoped`** [D] — Raise a payable (a supplier debt). Requires `payables:create`. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.
- **`list_payables_scoped`** [D] — List payables, newest first. `status` optionally filters to one lifecycle state. Requires `payables:view`. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before the status filter is parsed, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`record_payable_payment_scoped`** [D] — Record a payment against a payable (partial or full settlement). Requires `payables:settle`. Returns the updated payable; the payment history is a. With the `payable` control mapping active, posts a balanced settlement journal (debit payable control, credit tender) in the same transaction; a missing/inactive tender mapping rolls the payment back (`Validation` on `ledger`). A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.
- **`write_off_payable_scoped`** [D] — Write off a payable (forgive the remaining balance). Requires `payables:writeoff` — a money-destruction action, terminal and audited. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.

### `commands::pos` (18)

- **`add_line_scoped`** [D+T] — Add a line to an active cart in the store resolved from a session token. ADR #7.
- **`complete_sale_scoped`** [D+T] — Complete a sale within the store resolved from a session token. Blank (empty or whitespace-only) split `gateway_status`/`gateway_reference`/`gateway_response` fields are treated as absent when tender states are stamped — a blank status derives the ADR-64 state and a blank reference/response corroborates nothing; a non-blank explicit state is never re-derived but is canonicalized trimmed/lowercased (` Settled ` stores `settled`; an unknown spelling still reaches the CHECK in canonical form). A non-blank `gateway_reference` is trimmed but never lowercased, so padded credit names and gift-card numbers stamp to the spelling downstream exact-match checks use.
- **`complete_sale_with_resolved_shortfalls_scoped`** [D+T] — Complete a sale with cashier-resolved shortfalls (split fulfillment). Allocations must be non-negative and sum exactly to the requested qty (summed in `i128`, so an overflowing sum cannot wrap into a match); any negative entry or mismatched sum refuses `Validation` on `resolutions` before any deduction, and zero entries are skipped.
- **`compute_cart_tax_scoped`** [D+T] — Compute cart tax for the store resolved from a session token. ADR #7. Pricing refuses a stored rate outside `0..=1_000_000` bps (`MAX_TAX_RATE_BPS`, the authoring ceiling) with `Validation` on `rate_bps` — never clamps — so a legacy or imported row the schema CHECK (`>= 0`, no ceiling) admitted cannot shrink or inflate the collectible total. A rate row scoped to a blank legal-entity or location id matches no resolver tier (NULL means tenant-global; blank is corrupt) and the walk falls back to the tenant-global rate. The store-wide default an unscoped sale prices from is the tenant-global tier only: a legal-entity or location default never leaks into unscoped pricing, and with no global default configured there is none.
- **`delete_held_cart_scoped`** [D+T] — Delete a held cart in the store resolved from a session token. ADR #7.
- **`get_cart_deduction_location_scoped`** [D+T] — Read the deduction-location info for a cart in the store resolved from a session token. ADR #7; the ambient unscoped name is retired (see [Names this page deliberately does not list](#names-this-page-deliberately-does-not-list)).
- **`get_held_cart_scoped`** [D+T] — Get a held cart from the store resolved from a session token. ADR #7.
- **`hold_cart_scoped`** [D+T] — Hold a cart in the store resolved from a session token. ADR #7.
- **`list_held_carts_scoped`** [D+T] — List held carts for the store resolved from a session token. ADR #7.
- **`list_open_bills_scoped`** [D+T] — List open bills for the store resolved from a session token. ADR #7.
- **`override_cart_deduction_location_scoped`** [D+T] — Override the deduction location lock on an active cart.
- **`override_line_price_scoped`** [D+T] — Override a line price within the store resolved from a session token.
- **`preview_promoted_total_from_lines_scoped`** [D+T] — Preview the promotion-reduced payable from raw cart lines. A blank or control-bearing line SKU refuses `Invalid` (`sku must not contain control characters`) rather than panicking; a padded real SKU previews under its trimmed identity.
- **`preview_promoted_total_scoped`** [D+T] — Preview the promotion-reduced payable for a cart without mutating it.
- **`set_cart_discount_scoped`** [D+T] — Set a cart discount within the store resolved from a session token.
- **`start_sale_scoped`** [D+T] — Start a new sale in the store resolved from a session token. ADR #7.

- **`publish_course_fired_scoped`** [D+T] — Publish one fired course for a completed sale (ADR #7).
- **`set_line_course_scoped`** [D+T] — Assign (or clear) the restaurant course on an active cart line (ADR #7).

### `commands::product_variants` (5)

Variant doors are gated on `products:read` (list/get), `products:create`, `products:update`, `products:delete`; blank sku/name, blank or control-carrying barcode, and invalid currency refuse `Invalid` before any write. On create and update, `price_minor` and `currency` must be provided together: exactly one present refuses `Invalid` ("price_minor and currency must be provided together") before any write — on update before the variant lookup, so no other patch field applies either; both absent means no price override on create and price unchanged on update.

- **`create_product_variant_scoped`** [D+T] — Create a product variant (scoped).
- **`delete_product_variant_scoped`** [D+T] — Scoped variant of `delete_product_variant` (ADR #7).
- **`get_product_variant_scoped`** [D+T] — Scoped variant of `get_product_variant` (ADR #7).
- **`list_product_variants_scoped`** [D+T] — Scoped variant of `list_product_variants` (ADR #7).
- **`update_product_variant_scoped`** [D+T] — Update an existing product variant (scoped).

### `commands::products` (15)

- **`adjust_stock_scoped`** [D+T] — Adjust stock for the store resolved from a session token. Requires `inventory:adjust`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before sku/reason/delta validation and any write or event — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal. On the tablet, terminal identity on a stock write is normalised strict-control: a padded cached/session terminal id is trimmed before it tags the write and stamps `source_terminal_id`, and a blank or control-carrying value reads as absent (no stamp) rather than naming a phantom terminal peers exact-match against — the adjustment itself still succeeds. (The desktop bridge door still stamps verbatim.)
- **`create_product_scoped`** [D+T] — Create a product within the store resolved from a session token.
- **`delete_product_scoped`** [D+T] — Delete a product within the store resolved from a session token.
- **`delete_recipe_scoped`** [D+T] — Delete the recipe for a composite product, store-scoped.
- **`get_product_track_serial_batch_scoped`** [D+T] — Store-scoped batch variant of `get_product_track_serial_batch`. ADR #7.
- **`get_product_track_serial_scoped`** [D+T] — Check whether a product tracks serial numbers, store-scoped. ADR #7.
- **`get_recipe_scoped`** [D+T] — Look up recipe ingredients for a composite product, store-scoped.
- **`list_products_scoped`** [D+T] — Fetch all products for the store resolved from a session token.
- **`list_warehouse_products_at_location`** [D] — Fetch inventory-tracked products with stock at a specific location.
- **`list_warehouse_products_scoped`** [T] — Session-scoped variant of `list_warehouse_products`.
- **`lookup_by_barcode_scoped`** [D+T] — Look up a product by barcode for the store resolved from a
- **`lookup_product_by_sku_scoped`** [D+T] — Look up a product by SKU for the store resolved from a
- **`record_product_search_scoped`** [D+T] — Record an acted-upon product search for the popularity index. Requires `products:read` on both shells, so a session that cannot read the catalog cannot inflate its ranking; the call is fire-and-forget, so a denied signal is simply not recorded.

Both product lookup doors and the `record_product_search_scoped` popularity-ledger write require `products:read`; the Staff preset holds that grant for register lookup, including cost-field visibility in lookup results. Product DTO projection (catalog list, both lookup doors, warehouse list) refuses a negative price (`Validation` on `price`) or negative cost (`Validation` on `cost_minor`, stored-reachable since the column has no CHECK) instead of forwarding either; zero stays legitimate and one such product fails the whole list. The same projection refuses a non-finite or negative `popularity_score` (`Validation` on `popularity_score`; zero stays legitimate). The same projection refuses an image slot outside 1..=5 or claimed by two images (`Validation` on `images`, naming the offending slot) instead of forwarding an invisible or shadowed image; boundary slots 1 and 5 stay legitimate and one such product fails the whole list. The modules-inventory mirror `get_product` refuses a stored negative price (`Validation` on `price_minor`) and a stored negative cost the same way, including from a restored/imported table rebuilt without the price CHECK; zero price stays legitimate. The same projection refuses a stored SKU over 50 chars (`Validation` on `sku`); the 50-char boundary stays legitimate. The same projection refuses an image hash outside the 16-lowercase-hex grammar in any slot (`Validation` on `images`, hash never echoed) rather than forwarding a hash consumers interpolate into image paths.
- **`set_recipe_scoped`** [D+T] — Set or update the recipe for a composite product, store-scoped. Ingredients must be retail products: a `restaurant` or `service` ingredient is refused `Validation` on `ingredient_product_id` ("ingredient {id} is a {type} product and tracks no stock checkout can deduct; recipe ingredients must be retail products"), because checkout deducts only stock-tracking ingredients — a stocked retail sub-assembly (a retail ingredient with its own recipe) stays legal. An ingredient whose recipe subtree reaches back to the parent is likewise refused `Validation` on `ingredient_product_id` ("ingredient {id} would create a recipe cycle back to {parent_id}"); a shared leaf (diamond) is not a cycle, and rewriting a member of an already-stored cycle to a leaf stays open as the repair. A refusal leaves the existing recipe unchanged.
- **`update_product_scoped`** [D+T] — Update a product within the store resolved from a session token.


### `commands::products_images` (3)

> Added 08-09-26. Every command in this module was registered and
> undocumented; these summaries are the commands own /// lines, and the
> parameter lists are in the module source.

Product image slot assignment (slots 1..=5). The bytes live on disk; these commands move the assignment rows.

- **`products_clear_image_scoped`** [D+T] — Remove the image at `slot` for `product_id`. Only the DB assignment is removed; the file on disk is left for the GC.
- **`products_list_images_scoped`** [D+T] — List the image assignments for a product (slots 1..=5), ordered by slot. The editor flow calls this on open to show the primary + alternatives.
- **`products_set_image_scoped`** [D+T] — Assign the image at `source_path` to `product_id` at `slot` (1..=5). The ingest pipeline runs entirely in Rust: `source_path` is the file.

### `commands::promotions` (7)

- **`apply_promotion_scoped`** [D+T] — Apply a promotion in the store resolved from a session token. ADR #7. Requires `promotions:apply`; a session without it is refused `PermissionDenied` and an unknown token `InvalidSession`, before the engine sees the sale/promotion pair. The promotion window is half-open `[starts_at, ends_at)`: at the exact `ends_at` instant the promotion is already expired.
- **`create_promotion_scoped`** [D+T] — Create a promotion in the store resolved from a session token. ADR #7. `starts_at`/`ends_at`, when set, must parse as RFC 3339 and form a non-empty half-open window; an unparseable, empty, or empty-window value is refused `Validation` naming the field.
- **`delete_promotion_scoped`** [D+T] — Delete a promotion in the store resolved from a session token. ADR #7.
- **`get_promotion_scoped`** [D+T] — Get a promotion from the store resolved from a session token. ADR #7. Requires `sales:process` or `promotions:edit`.
- **`get_sale_promotions_scoped`** [D+T] — Get sale promotions from the store resolved from a session token. ADR #7. Requires `sales:view`. A sale with no applications (including an unknown sale id) answers an empty list, not an error.
- **`list_promotions_scoped`** [D+T] — List promotions for the store resolved from a session token. ADR #7. Requires `sales:process` or `promotions:edit`.
- **`update_promotion_scoped`** [D+T] — Update a promotion in the store resolved from a session token. ADR #7. The same promotion-window validation as create applies.

### `commands::purchasing` (10)

- **`create_purchase_order_scoped`** [D+T] — Scoped variant of `create_purchase_order` (ADR #7). PO line SKUs are trimmed at creation before the catalog lookup, storage, and the returned line, so a padded spelling of a known SKU is stored canonically and receiving can resolve it; a blank or unknown trimmed SKU still refuses with `Validation` on `sku` and writes nothing.
- **`create_supplier_scoped`** [D+T] — Scoped variant of `create_supplier` (ADR #7).
- **`get_purchase_order_scoped`** [D+T] — Scoped variant of `get_purchase_order` (ADR #7).
- **`get_supplier_scoped`** [D+T] — Scoped variant of `get_supplier` (ADR #7).
- **`list_purchase_orders_scoped`** [D+T] — Scoped variant of `list_purchase_orders` (ADR #7).
- **`list_suppliers_scoped`** [D+T] — Scoped variant of `list_suppliers` (ADR #7).
- **`receive_purchase_order_scoped`** [D+T] — Scoped variant of `receive_purchase_order` (ADR #7).
- **`receive_purchase_order_with_lines_scoped`** [D+T] — Scoped variant of `receive_purchase_order_with_lines` (ADR #7).
- **`update_po_status_scoped`** [D+T] — Scoped variant of `update_po_status` (ADR #7). Status moves are a closed transition table (`Store::update_po_status` in `crates/kasirmu-core/src/db/purchase_orders.rs`, `d9a08b12f`): `draft` may move to `pending`, `approved`, or `cancelled`; `pending` to `approved` or `cancelled`; a same-status write for `draft`/`pending`/`approved`/`cancelled` succeeds without changing the status. `approved` leaves only through the receive verbs, `cancelled` and `received` are terminal, and `received` is never reachable by a status write. Every other move — including `approved` → `cancelled`, any move out of `cancelled` or `received`, and a stored status outside the table — refuses with `Validation` on `status` (`cannot move a {current} purchase order to {new}`) and writes nothing.
- **`update_supplier_scoped`** [D+T] — Scoped variant of `update_supplier` (ADR #7).

### `commands::qris_auto` — Dynamic QRIS (2)

Dynamic QRIS, desktop and tablet. Both are scoped, per ADR #7, and both require `sales:process` (`sales:view` cannot issue or poll a charge; a blank or unknown token refuses `InvalidSession`, a trashed or deactivated holder `PermissionDenied`).

- **`qris_auto_charge_scoped`** [D+T] — Issue a dynamic Midtrans QRIS charge for a sale (scoped, ADR #7). A stored sync URL the enabled-target validator would refuse reads as not configured and refuses `Invalid` ("Cloud sync is not configured — QRIS Auto needs the server URL and API token") before the sale-total binding check, with no egress and no credential presented; no QR is issued.
- **`qris_auto_status_scoped`** [D+T] — Poll a charge's settlement status (scoped, ADR #7). Same unusable-stored-URL not-configured refusal as `qris_auto_charge_scoped`; no poll is sent.

### `commands::qris_listener` (3)

- **`get_qris_listener_status_scoped`** [D+T] — Query status of the QRIS notification listener on Android. Enabled means an exact, case-sensitive package **and** class component in the `enabled_notification_listeners` setting (`package/class` entries, class spelled `.QrisNotificationListenerService` or fully qualified): a lookalike package, another app whose class name carries this package string, an entry under this package naming any other class (e.g. a stale component left by a class rename), or a malformed entry without a class part never reads as enabled, so QRIS auto-confirm is never armed on a listener that cannot fire.
- **`open_qris_listener_settings_scoped`** [D+T] — Open OS notification-listener settings (a no-op on desktop).
- **`simulate_qris_notification_scoped`** [D+T] — Simulate an incoming bank push notification, for test / development.

The Android parser only auto-confirms a settled incoming payment from an exactly allowlisted package name (case-sensitive, never prefix-matched). Non-settled, negated, promo/offer, outgoing-payment texts (including subject-less outgoing direction: a transfer/payment verb or noun followed within the clause by `ke`/`kepada`/`to` a named other party — `Transfer Rp 50.000 ke BUDI berhasil`, `Pembayaran QRIS Rp 50.000 ke TOKO MAJU berhasil`, `ke rekening <number>`, `ke saldo <name>`, the Android clause window spans 200 characters, so a date/time/reference number between verb and destination (`Pembayaran QRIS sebesar Rp 50.000 pada 01/01/2027 pukul 13.00 dengan nomor referensi … ke TOKO MAJU berhasil`) still refuses, never crossing a sentence stop, while the Rust twin still bounds its window at 80 — a fail-safe-on-Android divergence whose port is owed — including passive forms — `Dana Rp 50.000 berhasil dikirim ke BUDI`, `Rp 50.000 berhasil dibayar ke TOKO MAJU`, `dikirimkan ke …` — while `dibayar oleh <payer>` and `dikirim ke rekening kamu` remain settled-incoming and still parse — plus `dana`/`uang`/`saldo keluar` and `payment sent`; destinations naming the owner's own account — `ke rekening/saldo/akun/dompet/toko kamu|anda`, `ke kamu|anda`, `to you/your …`, or a bare trailing `ke saldo/rekening/akun/dompet` — still parse as settled incoming; wallet-brand destinations such as `ke OVO Anda` parse only in the Rust twin — the Android parser refuses them to manual confirmation, a fail-safe divergence pinned in the parity gate), wallet top-up texts (`top up`/`top-up`/`topup`, `isi saldo` — the merchant funding their own e-wallet, even when notified as `berhasil`/`diterima`/`saldo masuk`), and outgoing-spend texts (shopping `berbelanja` / `belanja qris|online|di|Rp`, bill payment `pembayaran PLN/listrik/BPJS/PDAM/Telkom/Indihome/internet/telepon/pascabayar/pajak/kartu kredit`, debt repayment `pembayaran pinjaman/kredit/utang/hutang` (plain `kredit`, not only `kartu kredit`), expense/balance-decrease phrasing (`pengeluaran`/`pengeluaranmu`/`pengeluarannya`, `berkurang` — money leaving the same e-wallet, refused even beside `berhasil`, in both the Android parser and its Rust twin), `withdraw`/`cash-out`, `isi ulang` — distinct from `isi saldo` — and instalments `cicilan`/`angsuran`), and outgoing auxiliary-subject texts (the account holder as paying subject — `anda`/`kamu` with up to three auxiliaries `telah`/`sudah`/`baru` (with or without `saja`)/`berhasil` before `membayar`/`mengirim`/`mentransfer`/`melakukan pembayaran` and kin, e.g. `Anda sudah membayar Rp 50.000`, `Kamu baru membayar Rp 50.000 via QRIS`, and the English three-auxiliary chain `you have just successfully paid…`; payer-subject incoming, `anda sudah menerima pembayaran`, `Anda baru menerima pembayaran…` and `you have just successfully received…` still parse — the `baru`-without-`saja` form and the three-auxiliary bound are Android-only today, the Rust twin still requires `baru saja` and caps the chain at two on both sides, a fail-safe divergence whose port is owed), and owner-as-payer forms with no destination (English `you paid/sent/transferred…`, `your (QRIS) payment/transfer…`, Indonesian possessives `pembayaran/transfer/pengiriman (QRIS) anda|kamu` and `pembayaranmu` and kin, in both the Android parser and its Rust twin; you/your receiving forms and destinations naming the owner's own account still parse) are refused, as are abbreviated amounts (`Rp50rb`, `Rp2M`, `Rp50ribuan`, possessive `-nya` forms glued or hyphenated after the bare or `-an` suffix — `Rp50rbnya`, `Rp 50 ribunya`, `Rp50ribuannya`, `Rp1jtannya` — and grouping-whitespace-separated forms such as `Rp 50 rb` with a non-breaking, thin, or narrow non-breaking space before the suffix) whose scale would have to be guessed (a possessive on a full figure, `Rp 50.000nya`, is not a multiplier and still parses), and space-grouped amounts (`Rp 50 000`, `50 500 Rp`), separator-grouped amounts — a punctuation, symbol or modifier-letter separator grouping exactly three digits (`Rp 50-000`, `Rp 50/000`, `Rp 50_000`, `Rp 50'000`, `Rp 50:000`, `Rp 50;000`, the en/em-dash, unicode-minus, middle-dot and bullet spellings, and equally a typographic apostrophe (U+2019), modifier-letter apostrophe (U+02BC), fullwidth colon/semicolon, Arabic thousands separator (U+066C), one-dot leader (U+2024) or `|`, `~`, `+`, backtick, backslash, in prefix or suffix form — `50/500 Rp`, `50:500 Rp`) — figures continuing in non-ASCII number characters (fullwidth or Arabic-Indic digits after an ASCII group, or a non-ASCII digit immediately before a suffix-form figure), and exponent amounts (`Rp 5e4`, `5e4 Rp`) whose captured group is not the amount; a refused notification falls back to manual confirmation. The widened separator set and the non-ASCII-digit refusal are Android-only today — the Rust twin still spells only `-/_'` with no non-ASCII continuation, so such a figure there still truncates to its first group, a divergence whose port is owed. Keyword matching runs on two lowercased copies of the text, plus a refusal-only third reading described below: one with every Unicode-whitespace/format run (NBSP, em space, zero-width characters, soft hyphen, BOM, U+0085) collapsed to one space, and one with format characters stripped and Unicode whitespace collapsed — so a reject, outgoing, or top-up phrase joined by such characters (`tidak` + NBSP + `diterima`, `isi` + ZWSP + `saldo`) and one split inside a word by a zero-width character (`ga` + ZWNJ + `gal`, `mem` + ZWSP + `bayar`, `topu` + ZWSP + `p`) are both refused exactly as their plain spellings, and an incoming phrase in either reading still parses. Both parsers additionally scan a refusal-only third reading with exotic whitespace (NBSP and kin) and format characters removed outright — where the Android parser's format-character set is now every Unicode category-Cf character (left-to-right/right-to-left marks, bidi embeddings/isolates, and the Arabic letter mark included, in the keyword scan, the amount guards, and the attached-sign check alike) while the Rust twin still enumerates the six zero-width/soft-hyphen/BOM characters, a fail-safe divergence since the wider set only widens refusal — so a reject, top-up, or outgoing word split inside itself by such a character (`ga` + NBSP + `gal`, `Anda memba` + NBSP + `yar`) still refuses; the payment keyword is deliberately not scanned in that reading, so an incoming phrase split the same way falls back to manual confirmation instead of auto-confirming, and ASCII whitespace is never joined across. Amount and sender extraction keep the original text, so raw-text identity stays byte-faithful. The gap between the currency token and the figure is Unicode whitespace in both parsers (`Rp` + NBSP/thin/narrow-no-break space or U+0085 + figure, and the suffix form likewise, signed forms included, so a Unicode-separated signed figure still poisons); format characters are not in the gap set (`Rp` + ZWSP + figure stays refused). A sign separated from the figure only by invisible format characters (`-`+ZWSP+`Rp 50.000`, `-`+ZWJ+`50.000 Rp`, unicode minus included) is still an attached sign in the Android parser and poisons the figure, so money leaving never auto-confirms; whitespace between sign and figure remains a spaced dash (punctuation), and a format character elsewhere in settled text still parses. The Rust twin does not yet skip format characters in its attached-sign check, so this refusal is Android-only today. A separator-grouped figure labelled as a balance or fee is set aside like other non-payment figures, so it does not poison a separate payment figure. The exact-amount notation (`Rp 50.000,-`) and a dash-separated date after a plain figure still parse. Group-summary notifications are dropped before parsing (the aggregate amount never auto-confirms; child notifications still arrive individually), an unreadable notification drops only itself, and a blank title contributes nothing to the parsed text rather than a literal placeholder. Delivery dedupe is atomic: concurrent identical posts confirm once, never twice. The dedupe identity is package, amount, timestamp, sender (compared case- and Unicode-whitespace-insensitively, U+0085 included; extraction likewise treats Unicode whitespace as the separator around `dari` and inside two-word names) and the raw text normalized over Unicode whitespace (so an NBSP/em-space re-delivery is the same notification); sender and raw text additionally compare equal when they differ only by invisible format characters (every Unicode category-Cf character — soft hyphen, zero-width space/non-joiner/joiner, word joiner, BOM, left-to-right/right-to-left marks, bidi embeddings/isolates, and the Arabic letter mark included), under either reading — stripped (rejoining a split word) or spaced (separating joined words) — so an invisible-character re-delivery dedupes instead of double-confirming, which means two distinct senders paying the same amount in the same millisecond with identical text both deliver. Both forwarding paths to the WebView — the live `kasirmu:qrisPaymentNotification` event and the recent-payments bridge — carry the same payload shape including `senderName` (an explicit `null` when no sender was extracted, never a dropped key), so the auto-confirm fingerprint keeps those two payments distinct end to end and the second sale can auto-confirm. Balance-labelled figures are non-payment figures even when the text carries a character whose lowercase form changes length (such as U+0130): labels are matched on segments sliced from the original text, so index drift cannot hide a balance label from its figure and let a balance auto-confirm as a payment. Punctuation does not sever a balance/fee label from its figure either: the dot in `Saldo Rp. 50.000` belongs to the currency spelling, and a comma, semicolon, or line break between label and figure (`Saldo akhir, Rp 50.000`, a label line above the amount, or a label after the figure) is apposition, not a new clause — only a full stop with clause text after it bounds the label, so `Saldo akhir. QRIS masuk Rp 50.000` and `Saldo masuk Rp. 50.000` still parse as payments.

### `commands::refunds` (3)

- **`list_refunds_scoped`** [D+T] — List all refunds for a sale from the store resolved from a session token. Requires `sales:process`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`lookup_sale_by_receipt_barcode_scoped`** [D+T] — Look up a sale by receipt barcode from the store resolved from a session token. Requires `sales:process`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`process_refund_scoped`** [D+T] — Process a refund within the store resolved from a session token. Requires `sales:refund`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal. Loyalty reversal on refund is proportional to the cumulative refunded share and capped at the sale's award: an over-refund (e.g. duplicate refunds applied from two terminals) never reverses more points than were earned, and a prior reversal already beyond the cumulative target reverses nothing rather than crediting points back.

### `commands::receipt_format` (3)

Three layers of one receipt format: the terminal override, the workspace layout record, and the primary legal entity's statutory content.

- **`get_receipt_format_scoped`** [D+T] — Read the effective receipt format for the session's terminal (or the store default when none is bound). Requires `settings:read`, plus the ADR #47 location-resource gate on each location the caller names — a non-blank workspace layer and/or the bound location of a named terminal — so a sibling location's format does not read on `settings:read` alone.
- **`set_receipt_content_scoped`** [D+T] — Replace the primary legal entity's statutory content record and return the freshly effective format. Requires `settings:edit` plus the ADR #47 location-resource gate on the primary location the entity is resolved through, on both shells; no primary location or no linked legal entity fails closed `Invalid`.
- **`set_receipt_layout_scoped`** [D+T] — Replace the workspace-layer layout record for the session's store db. Requires `settings:edit` plus the ADR #47 location-resource gate on the named workspace layer, on both shells — a sibling location's layout does not write on `settings:edit` alone.

### `commands::regional` (3)

Regional slice 2/3 — the per-location regional configuration, read and write — and slice 7, the
compiled cold-boot market profile.

- **`get_regional_config_scoped`** [D+T] — Read the effective regional configuration for one location of the session's store. Requires `settings:read` on both shells.
- **`set_regional_config_scoped`** [D+T] — Write the regional configuration for one location of the session's store. Requires `settings:edit` plus the ADR #47 location-resource gate on the named `location_id`, on both shells (shared `kasirmu_bridge::regional::set_scoped` body) — a caller whose assignment covers a different location is refused `PermissionDenied` and nothing is written; `settings:edit` alone does not authorise the write.
- **`get_active_market_profile_scoped`** [D+T] — Read the compiled, locked market profile for one location of the session's store. Gate `settings:read` in `kasirmu_bridge::regional`; loaded once on cold boot and cached in application state, so **zero database reads happen during the sale lifecycle**. Registered in both shells (`apps/desktop-tauri/src/app_builder.rs:566`, `apps/mobile-tauri/src/app_builder.rs:396`).

### `commands::reports` (25)

- **`build_custom_report_scoped`** [D+T] — Build a custom report for the session's store. Datasets: `sales`, `inventory`, `customers`, `staff`, `tax_rates`, `shifts`; an unknown dataset or column refuses by name rather than being dropped. The money-bearing datasets (`sales.total_minor`, `inventory.price_minor`, `customers.total_spent_minor`) each offer a selectable `currency` column beside the amount it denominates. On the date-filtered datasets (`sales`, `customers`, `shifts`), both bounds present with `start_date` after `end_date` refuses `Validation` on `start_date` before querying (equal bounds are a single day); on `inventory`/`staff`/`tax_rates`, which have no date filter, any supplied bound refuses `Validation` naming it (`start_date` if both) rather than exporting the whole table as if date-scoped.
- **`get_basket_size_scoped`** [D+T] — Get average basket size for the session's store.
- **`get_basket_size_trend_scoped`** [D+T] — Get per-day basket size (mean line count) for the session's store.
- **`get_category_breakdown_scoped`** [D+T] — Get category breakdown for the session's store.
- **`get_category_forecast_scoped`** [D+T] — Get the next-period demand forecast per top category (simple linear fit
- **`get_category_popularity_scoped`** [D+T] — Get per-category popularity standings for the session's store: each
- **`get_category_popularity_trend_scoped`** [D+T] — Get the per-period popularity trend for the session's store: each of the
- **`get_customer_split_scoped`** [D+T] — Get new vs returning customer counts for the session's store. Blank or whitespace-only customer ids count as walk-ins like NULL — excluded from both counts, so new + returning partitions the distinct real customers with a completed in-range sale (store-local days).
- **`get_daily_revenue_scoped`** [D+T] — Get daily revenue for the session's store.
- **`get_discounts_summary_scoped`** [D+T] — Get discount usage summary for the session's store.
- **`get_hourly_heatmap_scoped`** [D+T] — Get hourly heatmap for the session's store.
- **`get_piutang_collections_scoped`** [D+T] — Get the piutang (receivable) collections report for the session's store. ADR #7.
- **`get_hourly_occupancy_scoped`** [D+T] — Completed table-bound orders per hour of day for the session's store.
- **`get_inventory_trend_scoped`** [D+T] — Get daily units sold (the inventory trend line) for the session's store.
- **`get_inventory_turnover_scoped`** [D+T] — Get a stock-turnover snapshot for the session's store at one location. Units sold are net of refunded units (returned units are back on the shelf), matching the inventory trend.
- **`get_low_stock_alerts_scoped`** [D+T] — Get low stock alerts for the session's default store location.
- **`get_menu_engineering_scoped`** [D+T] — Get menu engineering for the session's store. Currency grouping is trim/case-insensitive (`UPPER(TRIM(currency))` on both sale and refund aggregates), so spelling variants merge into one normalised-code row and a cross-spelling refund nets. Rows group by (unit price, resolved unit cost); when a product sold at several price/cost points, the reported unit price/cost and margin per unit are those of the highest-revenue point, while totals aggregate every point. Both date bounds must be real zero-padded `YYYY-MM-DD` calendar days; a malformed or non-existent day refuses as validation naming the field, and a reversed range (`start_date` after `end_date`) refuses `Validation` on `end_date` rather than reporting an empty period with zero medians. A real day whose store-local edge has no representable UTC instant (e.g. `end_date` `9999-12-31` in a UTC store, `start_date` `0000-01-01` at +07:00) likewise refuses `Validation` naming that bound. A blank/garbage stored currency code — on a sale row or a refund row — likewise refuses `Validation` on `currency` rather than denominating money in no currency. A legacy line with no product snapshot resolves its SKU to the sale tenant's own product first (refund aggregate via the refund tenant), so a SKU shared across tenants never books another tenant's cost or identity.
- **`get_monthly_revenue_scoped`** [D+T] — Get monthly revenue for the session's store. A range cutting a month counts revenue, refunds, COGS and refunded cost only for in-range rows, so the partial bucket conserves against the daily sum over the same range instead of importing out-of-range cost.
- **`get_payment_method_breakdown_scoped`** [D+T] — Get revenue split by payment method for the session's store.
- **`get_sale_line_margins_scoped`** [D+T] — Get per-line cost and margin for a single sale (HPP exposure). Rows carry the line's normalised `currency` denominating every minor-unit figure; a blank/garbage stored line currency refuses the whole query `Validation` on `currency`, and a lowercase/padded legacy spelling canonicalises. A legacy line with no product snapshot resolves its SKU to the sale tenant's own product first for fallback name/cost, never another tenant's while the sale tenant has the SKU.
- **`get_table_turnover_scoped`** [D+T] — Completed table-bound orders per day for the session's store.
- **`get_top_products_scoped`** [D+T] — Get top products for the session's store with a bounded limit.
- **`get_voided_items_scoped`** [D+T] — Get the top voided product lines for the session's store.
- **`get_voided_sales_summary_scoped`** [D+T] — Get voided-sale totals for the session's store.
- **`get_weekly_revenue_scoped`** [D+T] — Get weekly revenue for the session's store. A range cutting a week counts revenue, refunds, COGS and refunded cost only for in-range rows, so the partial bucket conserves against the daily sum over the same range instead of importing out-of-range cost.

### `commands::scale` (2)

- **`list_scale_devices_scoped`** [D+T] — List scale devices. Requires `settings:read` or `sales:process`.
- **`read_scale_weight_scoped`** [D+T] — Read the current weight from the registered weight scale. Requires `sales:process` or `inventory:view`.

### `commands::security` (2)

- **`get_key_rotation_info_scoped`** [D] — Get the current key rotation status (key age, creation timestamp; session-scoped). Requires `security:manage`; a trashed-but-active caller account is refused `PermissionDenied` before any keyring access — session revalidation is windowed, so the door re-reads the live account directly. A blank or whitespace-only stored secret reads as no key (`has_key=false`); a padded real secret still counts.
- **`rotate_encryption_key_scoped`** [D] — Rotate (re-generate) the encryption key; the only registered rotation path (the ungated twin is retired). Requires `security:manage`; a trashed-but-active caller account is refused `PermissionDenied` before any keyring access, so a dead account's still-live token cannot rotate the at-rest key.

### `commands::settings` (17)

- **`gateway_status`** [D+T] — Report which payment gateways have credentials configured. A blank or whitespace-only stored credential reads unconfigured, never online; only booleans leave the backend.
- **`get_credit_settings_scoped`** [D+T] — Scoped variant of `get_credit_settings` (ADR #7).
- **`get_deployment_info`** [D+T] — Read-only deployment metadata for the signed-in operator. Authenticates the session and checks `settings:read` inline (category 2 unscoped command).
- **`get_hardware_settings_scoped`** [D+T] — Get hardware settings (scoped — multi-phase with session validation). Profiles key by the bound terminal id (`unknown` when unbound); a blank, control-carrying, or path-shaped id registers no profile rather than falling back.
- **`get_receipt_settings_scoped`** [D+T] — Get receipt settings resolved from a session token. ADR #7.
- **`get_setting_scoped`** [D+T] — Read a single setting value by key, resolved from a session token (ADR #7).
- **`get_store_settings_scoped`** [D+T] — Get store settings resolved from a session token. ADR #7.
- **`get_user_preferences_scoped`** [D+T] — Get user preferences resolved from a session token. ADR #7. The holder must be live: a missing, deactivated, or trashed (`deleted_at` set) account is refused `InvalidSession` before any read — session revalidation is windowed, so the door re-reads the live roster directly; no permission gate applies.
- **`list_credit_sales_scoped`** [D+T] — List credit sales for the store resolved from a session token. ADR #7.
- **`set_credit_settings_scoped`** [D+T] — Set credit settings resolved from a session token. ADR #7. A negative credit reminder interval or credit max limit is refused and nothing is written; a stored negative reminder interval reads back as the default (24 h), while a planted negative max limit still reads back (only the write doors refuse it).
- **`set_hardware_settings_scoped`** [D+T] — Set hardware settings resolved from a session token. ADR #7.
- **`set_receipt_settings_scoped`** [D+T] — Set receipt settings resolved from a session token. ADR #7. Negative receipt margins are refused and nothing is written; a stored negative margin reads back as the default (0 mm).
- **`set_setting_scoped`** [D+T] — Write (or overwrite) a single setting value resolved from a session token. ADR #7.
- **`set_settings_scoped`** [D+T] — Write (or overwrite) multiple settings in a single transaction, resolved from a session token. ADR #7.
- **`set_store_settings_scoped`** [D+T] — Set store settings resolved from a session token. ADR #7. Known gap (`STORE-SEPARATOR-UNPERSISTED-01`): the write path does not persist `thousands_separator`, so a supplied value is silently dropped and the read door answers the stored value (default `comma`); the read projection itself honours the stored key.
- **`set_user_preferences_scoped`** [D+T] — Set user preferences resolved from a session token. ADR #7. The holder must be live: a missing, deactivated, or trashed (`deleted_at` set) account is refused `InvalidSession` and nothing is written; no permission gate applies, and the batch caps still bound live writes.
- **`settle_credit_scoped`** [D+T] — Settle a credit sale resolved from a session token. ADR #7.

### `commands::setup` (5)

- **`get_enabled_features`** [D+T] — Return the list of currently-enabled feature keys.
- **`seed_default_roles_scoped`** [D+T] — Requires the `staff:manage_roles` permission. Re-syncing also un-trashes preset rows.

- **`get_first_run_state`** [D+T] — The first-run state for one terminal (ADR #56 §2.1); replaces the retired `get_setup_status` boolean.
- **`get_preset_features`** [D+T] — Return the feature keys a store-type preset enables.
- **`provision_device`** [D+T] — Provision this terminal in one idempotent transaction (ADR #56 §2.2). Requires a live owner account: a missing, deactivated, or trashed holder, like a non-owner, is refused `PermissionDenied`.

### `commands::shifts` (8)

- **`close_shift_scoped`** [D+T] — Close a shift in the store resolved from a session token. ADR #7. Requires `shifts:close`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after id validation and the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.
- **`create_cash_payout_scoped`** [D+T] — Scoped variant of `create_cash_payout` (ADR #7). Requires `payments:cash`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after shift-id/amount validation and the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal. With both `expense` and `cash` mappings active, posts a balanced payout journal (debit expense, credit cash) in the same transaction; a posting failure rolls the payout back.
- **`get_active_shift_scoped`** [D+T] — Get the active shift for the session user from the store-scoped DB. ADR #7. Deliberately not permission-gated (the session identity scopes the row to the caller), but the holder is re-read on the live roster: a trashed or deactivated caller account is refused `InvalidSession` before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_shift_expected_cash_scoped`** [D+T] — The drawer expectation a close would store, without closing anything; the same five terms `close_shift_with_actor` uses, read-only preview, no transaction (SHIFT-EXPECTED-CASH-MISSING-TERMS-01). Refuses a closed shift. Requires `shifts:close`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after id validation and the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_shift_report_scoped`** [D+T] — Scoped variant of `get_shift_report` (ADR #7). Requires `shifts:view_any`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after shift-id validation and the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_shift_scoped`** [D+T] — Scoped variant of `get_shift` (ADR #7). Requires `shifts:view_any`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after id validation and the permission check, before any read — session revalidation is windowed, so the door re-reads the live account directly.
- **`list_shifts_scoped`** [D+T] — List shifts for the store resolved from a session token. ADR #7. Requires `shifts:view_any`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before the store is resolved or read — session revalidation is windowed, so the door re-reads the live account directly.
- **`open_shift_scoped`** [D+T] — Open a shift in the store resolved from a session token. ADR #7. Requires `shifts:open`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.

### `commands::staff` (16)

- **`bootstrap_owner`** [D+T] — Create the first owner user in a fresh installation.
- **`create_role_scoped`** [D+T] — Create a custom role: a named key-set row in the same vocabulary enforcement already speaks (ADR #47 ruling 4). The authoring ceiling refuses grants the caller does not hold; only a caller whose effective role is the builtin Owner **and** whose stored grants still carry `*` is exempt — an Owner row with unreadable or narrowed grants is judged by what it holds.
- **`create_staff_scoped`** [D+T] — Create a staff member. Caller identity is resolved from the session token. Assigning a role whose stored grants cannot be parsed is Owner-only (a `*` holder): unreadable grants are unprovable, never the empty set, so `staff:manage_roles` alone refuses with "only an Owner may assign a role whose grants cannot be read".
- **`delete_role_scoped`** [D+T] — Delete an authored role. Refused for preset ids and for any role still referenced. The second guard.
- **`get_staff_profile_scoped`** [D+T] — Load a staff member's full profile as the session user sees it (ADR #35
- **`list_permission_keys_scoped`** [D+T] — List the registered permission keys. Without this the authoring UI would have to hardcode the vocabulary, which.
- **`list_role_holders_scoped`** [D+T] — List the accounts that hold one role, org-wide. No store filter, deliberately: `users`, `assignments` and `roles` are.
- **`list_roles_scoped`** [D+T] — List roles. Caller identity is resolved from the session token.
- **`list_staff_scoped`** [D+T] — List staff members. Caller identity is resolved from the session token.
- **`update_role_scoped`** [D+T] — Re-name, re-describe, or re-grant an authored role. Editing re-points every holder, so the grant set is validated against the caller's held grants under the same authoring ceiling as create (the Owner exemption requires the `*` grant still stored).
- **`update_staff_scoped`** [D+T] — Update a staff member. Caller identity is resolved from the session token. Reactivating an inactive member (stored `is_active` exactly 0) walks the same in-transaction staff quota gate as creating one — the census counts `is_active = 1`, non-trashed, owner-excluded rows, so deactivate → create → reactivate cannot exceed the tier cap. A stored `is_active` outside {0, 1} is refused `Validation` on `is_active` by the pre-update projection read and the row is left untouched; it is never read as already-active, so it cannot slip past the quota census. The unreadable-grants rule applies on edit too: a grant-limited caller may not reset the PIN of an account holding a role whose stored grants cannot be parsed, and handing such a role to another account is Owner-only; editing its existing holder in place or demoting them to a readable role stays allowed with `staff:manage_roles`.

- **`delete_staff_scoped`** [D+T] — Move a staff member to the trash (the soft delete, 90-day retention window).
- **`list_role_trash_scoped`** [D+T] — The role trash, newest first. Runs the 90-day purge sweep before listing.
- **`list_staff_trash_scoped`** [D+T] — The staff trash, newest first. Runs the 90-day purge sweep before listing.
- **`restore_role_scoped`** [D+T] — Take a custom role back out of the trash. Restoring revives the role's grants whole for every holder.
- **`restore_staff_scoped`** [D+T] — Take a staff member back out of the trash (they come back INACTIVE).

### `commands::stock_transfers` (10)

- **`add_stock_transfer_line_scoped`** [D+T] — Add a transfer line in the session-scoped store.
- **`cancel_stock_transfer_scoped`** [D+T] — Cancel a transfer in the session-scoped store.
- **`create_stock_transfer_scoped`** [D+T] — Create a stock transfer in the store resolved from the session token. Creation refuses with `Validation` on `destination_location` when source and destination resolve to the same location, including one end naming the canonical default location while the other defaults to it; only the legacy `None`/`None` pair may resolve to the canonical location on both sides.
- **`get_stock_transfer_lines_scoped`** [D+T] — Get transfer lines from the session-scoped store.
- **`get_stock_transfer_scoped`** [D+T] — Get a stock transfer from the session-scoped store.
- **`list_in_transit_transfers_scoped`** [D+T] — List in-transit transfers with their line items in one batch request.
- **`list_stock_transfers_scoped`** [D+T] — List stock transfers from the session-scoped store.
- **`receive_stock_transfer_scoped`** [D+T] — Receive a transfer, attributing the actor to the authenticated session.
- **`remove_stock_transfer_line_scoped`** [D+T] — Remove a transfer line in the session-scoped store.
- **`send_stock_transfer_scoped`** [D+T] — Send a transfer in the session-scoped store.

### `commands::locations` (9)

> Renamed from `store_profiles` in the store→location rename (`10260a035`/`c9d0ec95f`
> core SQL 09-06, `54470e277` wire field 09-07, `1b3e71798` entitlements 09-08). Every
> name below was verified 08-09-26 against `apps/desktop-tauri/src/commands/locations.rs`
> — all eight `pub async fn` in that file, with that file's own `///` summaries. Seven of
> the eight are in `apps/desktop-tauri/src/lib.rs` (`:1194`–`:1200`); **the eighth,
> `get_primary_location`, is defined but wired into no handler at all.** It stays listed
> because this page is derived from `#[tauri::command]` definitions, per this header's own
> first sentence — a page derived from the handlers would have silently dropped a command
> the front-end cannot call. None of the eight is in a tablet handler. That first draft
> said "all eight are registered" and the checker answered by moving its own count the
> wrong way, 85 unwired became 86: the tool caught my assertion inside the same edit that
> introduced it.
> Note the pre-rename rows said "Scoped variant of `create_store_profile`" and so on:
> **no such unscoped command has ever existed in either app.** The deprecated
> `store_profile` SQLite service aliases in
> `crates/kasirmu-core/src/db/locations.rs` were retired 2026-12-25 (zero callers);
> they were never IPC surface. A doc comment pointing at one of those as a command is
> how 7 rows came to look like live API.
> **Changed 2026-12-31:** `get_primary_location` is deleted (listed under
> Retired unscoped twins below); both shells pin defined = registered, so no
> annotated command sits outside a handler — see
> [Defined but in no handler](#defined-but-in-no-handler-0-names).
> The section keeps nine `_scoped` commands (seven location-profile, two
> ticket-prefix), all of which are registered in the desktop handler.

- **`list_locations_scoped`** [D+T] — List location profiles for the session's tenant (ADR #7).
- **`get_location_profile_scoped`** [D+T] — Get a location profile for the session's tenant (ADR #7).
- **`get_primary_location_scoped`** [D+T] — Get the primary location for the session's tenant (ADR #7).
- **`create_location_profile_scoped`** [D+T] — Create a location profile for the session's tenant (ADR #7).
- **`update_location_profile_scoped`** [D+T] — Update a location profile for the session's tenant (ADR #7).
- **`set_primary_location_scoped`** [D+T] — Set a location as primary for the session's tenant (ADR #7).
- **`delete_location_profile_scoped`** [D+T] — Delete a location profile for the session's tenant (ADR #7).

- **`get_location_ticket_prefix_scoped`** [D+T] — Read one location's KDS ticket prefix for the session's tenant (`None` means no prefix).
- **`set_location_ticket_prefix_scoped`** [D+T] — Set (or clear) one location's KDS ticket prefix; returns the value as stored.

### `commands::subscription` (4)

- **`explain_feature_availability_scoped`** [D+T] — Explain WHY a feature is (un)available for the session user — the diagnostics surface behind support's "why can't I use X" question.
- **`get_over_quota_report`** [D+T] — The tenant-level over-quota assessment for the owner-facing remediation view (todo-global-saas-2.md §J downgrade item): which.
- **`get_subscription_capabilities`** [D+T] — Read the tenant's subscription capabilities and current usage.

- **`get_over_quota_report_scoped`** [D+T] — The `_scoped` twin of `get_over_quota_report` for the owner-facing remediation view.

### `commands::sync` (15)

- **`get_pg_sync_settings_scoped`** [D] — Get PG sync settings (scoped). A blank or whitespace-only stored password reads unconfigured (`has_password=false`).
- **`get_sync_plan_scoped`** [D+T] — Get sync plan (scoped). A stored URL the enabled-target validator would refuse reads as not configured (`ok=false`, status `Sync is not configured`); the stored key is not presented and no request is sent.
- **`get_sync_settings_scoped`** [D+T] — Get sync settings resolved from a session token. ADR #7. A blank or whitespace-only stored URL reads as unset and a blank stored key reports `has_api_key=false` (padded real values reported trimmed); at the runtime door (`SyncConfig::from_settings`) a blank URL is unconfigured and a blank key absent, with padded real values preserved verbatim. The PG twin reads blank host/port/dbname/user as unset the same way.
- **`pg_sync_start_scoped`** [D] — PG sync start (scoped).
- **`pg_sync_status_scoped`** [D] — PG sync status (scoped — SYNC_MANAGE, like the start/stop pair).
- **`pg_sync_stop_scoped`** [D] — PG sync stop (scoped).
- **`request_sync_token_scoped`** [D+T] — Request a sync token (scoped). A blank or whitespace-only stored server URL reads unconfigured (`ok=false`, status `No server URL configured`), and a present but unusable stored URL (embedded credentials, query, fragment, non-http(s), or no host) answers `ok=false`, status `Configured sync server URL is not usable`; either way no token request is sent and no admin key or URL credential is presented. A usable URL is trimmed before the request.
- **`sync_pull_scoped`** [D+T] — Sync pull (scoped — 4-phase with auth refresh + backup). A stored URL the enabled-target validator would refuse reads as not configured (zero counts, error `Sync is not configured or disabled`): no fetch, no credential presented, and no pre-pull backup is taken. The 401-retry re-read applies the same rule, so a URL turned unusable mid-flight is not retried under the fresh key. A snapshot pull never reactivates a locally trashed user: on conflict with a tombstoned row the pull forces `is_active` off while profile fields still sync, preserving the tombstone and the local PIN — a pull is not a restore door. Snapshot validation refuses the whole snapshot before any row is applied when a present identity is blank, padded, or control-bearing — product `id`/`sku`/`category_id`/`store_id`, tax-rate `id`/`legal_entity_id`/`location_id`, user `id`/`username`/`role_id` — with `Internal` naming the field and value. Absent optional references remain legitimate (uncategorised product, global-catalog row, unscoped tax rate), and interior whitespace is kept as part of the spelling. Present snapshot stamps (product `created_at`/`updated_at`/`price_updated_at`, tax-rate and user `created_at`/`updated_at`) must likewise parse as RFC 3339, sit at or after 2000-01-01, not exceed 24 hours of future skew, and `created_at` must not postdate `updated_at`, or the whole snapshot refuses `Internal` before applying; accepted stamps are stored canonicalized to UTC millisecond `Z`, with blank treated as absent.
- **`sync_run_scoped`** [D+T] — Sync run (scoped — 3-phase with auth refresh). A stored URL the enabled-target validator would refuse returns the not-configured outcome with the queue untouched and no credential presented; the 401-retry re-read applies the same rule.
- **`test_sync_connection`** [D+T] — Test the cloud sync connection by pinging the configured server. A stored URL the enabled-target validator would refuse (e.g. embedded credentials, query, or fragment) is not probed: it answers `ok=false`, status `Configured sync server URL is not usable`, with no egress and no credential presented.
- **`test_sync_connection_scoped`** [D+T] — Test sync connection (scoped). Same unusable-stored-URL refusal without egress as `test_sync_connection`.
- **`update_pg_sync_settings_scoped`** [D] — Update PG sync settings (scoped).
- **`update_sync_settings_scoped`** [D+T] — Update sync settings (scoped). Saving with sync enabled validates the target URL and refuses an unusable one; saving disabled stores the spelling as given (the egress doors above then read it as not configured until it is fixed). Storing a linked terminal credential follows the same rule: the terminal id and secret are stored atomically, but a present-but-unusable stored URL leaves sync disabled (even if it was enabled) and mints no token, preserving the stored URL and any prior API key for the operator to fix; a blank URL is pre-config and still enables.

- **`list_sync_conflicts_scoped`** [D+T] — List conflicts flagged for manager review. The credential-bearing client refuses redirects/proxies and fails closed if it cannot be built. A blank or whitespace-only stored sync API key sends no `Authorization` bearer, and a stored URL the enabled-target validator would refuse returns an empty list with no egress and no bearer presented.
- **`resolve_sync_conflict_scoped`** [D+T] — Record a manager's decision on a conflict. Returns `false` when the row was not open. The credential-bearing client refuses redirects/proxies and fails closed if it cannot be built. A blank or whitespace-only stored sync API key sends no `Authorization` bearer, and a stored URL the enabled-target validator would refuse returns `false` with no egress and no bearer presented.

### `commands::tables` (11)

- **`assign_table_order_scoped`** [D+T] — Assign an order to a table in the store resolved from a session token. ADR #7. On both shells the committed transition (occupied, sale linked) publishes a table-status frame to LAN peers; on the tablet a blank or control-carrying table id or sale link publishes nothing while the command still succeeds (`publish_table_status_transition`/`table_status_uplink`, `apps/mobile-tauri/src/commands/tables.rs:194`, `apps/mobile-tauri/src/lan_uplink.rs:125`).
- **`claim_table_lease_scoped`** [D+T] — Claim this terminal's real-time edit lease on a table, in the store resolved from a session token. Requires `TABLES_EDIT`; a blank, padded, or control-character `tab_id` (or a non-exact `table_number` when given) is refused at the door rather than broadcast as a phantom lease no peer can match. A second terminal's claim is answered with the holder instead of overwriting it. On the desktop, a poisoned lease-tracker lock (a prior panic under the guard) is recovered with a warning rather than refused: the tracker holds whole leases mutated by single insert/remove steps, so recovery preserves the current holder and a foreign claim still conflicts; the same recovery applies to release, replicated lease events, and the discovery lease snapshot, where an empty answer means genuinely no live lease. On the tablet, which has no lease tracker, the claim additionally remembers the broadcast table key per terminal+tab in a process-global map (poison-recovering; bounded at 512 entries — a re-claim of a remembered terminal+tab updates in place with no eviction, and a new claim at the bound evicts a single remembered entry, never the whole map, so other outstanding releases still publish their claimed table key; only the evicted claim's release falls back to the tab id and its peer lease can linger to TTL) so the release door, which carries only `tab_id`, can publish the key peers matched. The desktop discovery payload carries the union of every open store's active tables: a store that cannot be opened, locked, or read contributes nothing and is warn-logged while the remaining stores still publish, and a table id claimed more than once in the union publishes neither copy (warn-logged), since the peer applies the union into one database keyed by id; unambiguous tables still publish. A row a peer would refuse is likewise withheld (warn-logged with the withheld count) while the remaining tables publish: a blank, padded, or control-bearing table id or active-sale link, a blank name, a negative capacity, non-finite or out-of-plan geometry (positions/sizes outside 0-100, width or height under 2), or a status outside the floor-plan vocabulary, or unbelievable `created_at`/`updated_at` stamps - a present stamp that is not RFC 3339, predates the 2000-01-01 stamp floor, or is more than 24 hours ahead of the desktop clock, or a `created_at` after `updated_at` (`bounded_stamps`, `foundation/src/timestamp.rs:130`); blank stamps stay publishable as the legacy spelling of absent, which the peer treats as create-only, while a present `updated_at` is stored by the peer verbatim as the row freshness, so a garbled or far-future spelling would park that freshness beyond every legitimate later edit and freeze the peer floor plan - the peer validates the snapshot whole, so publishing one garbled legacy row would reject every healthy table on each reconnect (`collect_table_states`/`table_discovery_plausible`, `apps/desktop-tauri/src/setup_lan_tables.rs:33,106`). A replicated table-status frame gets the same verdict: a table id held by more than one readable open store moves neither copy and announces nothing (warn-logged), since the frame names no store; a uniquely held id applies to its holder only, an unreadable store withholds only itself, and the raw frame is still re-broadcast to peers. A frame whose `occurred_at` stamp does not parse as RFC 3339 is likewise refused whole before apply on either shell (warn-logged, moves and announces nothing), so a garbled stamp cannot wedge the floor plan against later legitimate transitions; parseable stamps keep core's freshness rule, including its five-minute future clamp.
- **`create_table_scoped`** [D+T] — Create a table in the store resolved from a session token. ADR #7.
- **`delete_table_scoped`** [D+T] — Delete a table in the store resolved from a session token. ADR #7.
- **`get_table_scoped`** [D+T] — Get a table from the store resolved from a session token. ADR #7. Requires `sales:process` or `sales:view` (both shells).
- **`list_sections_scoped`** [D+T] — List sections for the store resolved from a session token. ADR #7. Requires `sales:process` or `sales:view` (both shells).
- **`list_tables_scoped`** [D+T] — List tables for the store resolved from a session token. ADR #7. Requires `sales:process` or `sales:view` (both shells).
- **`release_table_scoped`** [D+T] — Release a table in the store resolved from a session token. ADR #7. On both shells the committed transition (cleaning, sale link cleared) publishes a table-status frame to LAN peers, under the same tablet identity rule as `assign_table_order_scoped` above.
- **`release_table_lease_scoped`** [D+T] — Release this terminal's edit lease on a table, in the store resolved from a session token. Requires `TABLES_EDIT`; a blank, padded, or control-character `tab_id` is refused at the door. The release publishes the table key the claim broadcast under. On the desktop the cart/tab id must resolve to exactly one lease held by this terminal: an ambiguous match (one cart held against two tables) or a match naming only another terminal's lease clears and publishes nothing and still returns success (warn-logged), so a release never frees an arbitrary or foreign table; when nothing matches, the bare cart key is published for receivers to resolve. On the tablet, the remembered key for this terminal+tab is published, falling back to `tab_id` when none is remembered (e.g. after a restart or a map clear), which receivers likewise resolve against the claim's held cart id. On both shells, both lease doors publish under the cached terminal identity normalised like the LAN daemon (padding trimmed, blank read as absent), falling back to `local-terminal` when the cache names nothing; on the desktop the claim label is the same normalised identity, falling back to `terminal`. A legacy padded provisioning row is never broadcast verbatim for peers to refuse — while caller-supplied `tab_id`/`table_number` remain exact-or-refused. The tablet uplink builders enforce the same normalisation a second time: claim and release frames publish tab, table, and terminal identities trimmed strict-control, a present-but-blank table number publishes nothing and never falls back to the tab key (only an absent one keys on the tab), and a blank or control-carrying identity on either frame publishes nothing (`table_lease_claim_uplink`/`table_lease_release_uplink`, `apps/mobile-tauri/src/lan_uplink.rs:159,207`).
- **`update_table_scoped`** [D+T] — Update a table in the store resolved from a session token. ADR #7.
- **`update_table_status_scoped`** [D+T] — Update a table's status in the store resolved from a session token. ADR #7. On the desktop, every committed table change that publishes (create, update, status, assign, release) normalises the carried row before sync: `table.id` and a present `active_sale_id` publish trimmed strict-control, a blank or control-carrying id or sale link publishes nothing (warn-logged, command still succeeds), and an absent sale link stays absent — a present-but-blank link is never published as absent, which would hand peers an occupied row with no sale (`table_status_event`/`publish_table_sync`, `apps/desktop-tauri/src/commands/tables.rs:77,92`).

### `commands::tax` (8)

- **`create_tax_rate_scoped`** [D+T] — Create a tax rate in the store resolved from a session token. ADR #7. Scope: at most one of `legal_entity_id`/`location_id`; a present-but-blank scope id refuses `Validation` naming that field (NULL means unscoped), checked first — when both ids are set and one is blank, the blank field is named (both blank names `legal_entity_id`), and the both-set mutual-exclusion refusal applies only when both spellings are well-formed. The default flag is per tier (tenant-global / legal-entity / location): claiming it clears only that tier's previous default.
- **`delete_tax_rate_scoped`** [D+T] — Delete a tax rate in the store resolved from a session token. Requires `SETTINGS_EDIT` and resource-gates the stored scope arm, so a scoped editor cannot archive another arm's rate. ADR #7.
- **`get_tax_rate_dependency_counts_scoped`** [D+T] — Get dependency (reference) counts for a tax rate in the store resolved
- **`list_category_tax_rates_scoped`** [D+T] — List category-to-tax-rate assignments for the store resolved from a session token. ADR #7. Rows follow category-list (name) order, categories with no assignment are omitted, and the rate ids within a row preserve assignment order.
- **`list_tax_rates_scoped`** [D+T] — List tax rates for the store resolved from a session token. ADR #7. A stored active rate outside `0..=1_000_000` bps (`MAX_TAX_RATE_BPS`) refuses the whole listing with `Validation` on `rate_bps` rather than vending a rate the authoring door rejects; an out-of-bound value on an archived row does not block the listing.
- **`set_category_tax_rates_scoped`** [D+T] — Set (replace) the tax rates assigned to a category in the store resolved
- **`update_tax_rate_scoped`** [D+T] — Update a tax rate in the store resolved from a session token. ADR #7. The same scope rule as create applies. A legacy update that omits scope and window entirely on a row stored scoped or windowed preserves the stored scope/window (it does not widen the row to tenant-global), and its default claim clears only its own tier. The legacy arm's returned DTO carries the row's stored `created_at` (re-read after the write), matching the scoped arm and the list door — never the legacy core writer's empty stamp. Pinned by `legacy_update_dto_carries_the_stored_created_at`.

- **`list_tax_rate_rounding_modes_scoped`** [D+T] — The statutory rounding directive of each named rate row, in one batch read (E1-5).

### `commands::terminals` (16)

- **`clear_device_binding_scoped`** [D+T] — Clear a device binding in the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`delete_terminal_override_scoped`** [D+T] — Delete a terminal override in the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`delete_terminal_profile_scoped`** [D] — Delete a terminal profile in the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`delete_terminal_scoped`** [D+T] — Delete a terminal in the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_device_binding_scoped`** [D+T] — Get device binding from the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_terminal_profile_scoped`** [D] — Get a terminal profile from the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`get_terminal_scoped`** [D+T] — Get a terminal from the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`list_terminal_overrides_scoped`** [D+T] — List terminal overrides from the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`list_terminal_profiles_scoped`** [D] — List terminal profiles from the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`list_terminals_scoped`** [D+T] — List terminals from the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`ping_terminal_scoped`** [D+T] — Ping a terminal in the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`register_terminal_scoped`** [D+T] — Register a terminal in the store resolved from a session token. Blank, padded, or control-character `name`/`device_id` values are refused before the session, `terminals:register` permission, and subscription checks. The terminal management screen sends a blank (empty or whitespace-only) optional shared secret or metadata field as absent (`null`); a non-blank secret is sent exactly as typed, while metadata is trimmed before sending. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`set_device_binding_scoped`** [D+T] — Set a device binding in the store resolved from a session token. ADR #7. Identities are validated first, then scope-aware `terminals:edit` is required for **both** the session store and the caller-supplied bound store (global assignments and legacy users without an assignment stay unrestricted), before the named terminal is read — a branch-scoped editor cannot bind the device into a store outside their assignment, and terminal existence cannot be probed ahead of the gate, on either shell. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`set_terminal_override_scoped`** [D+T] — Set a terminal override in the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`set_terminal_profile_scoped`** [D] — Set a terminal profile in the store resolved from a session token. ADR #7. A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.
- **`update_terminal_scoped`** [D+T] — Update a terminal in the store resolved from a session token. ADR #7. On the tablet, a present blank, padded, or control-character `name`/`device_id` is refused `Invalid` naming the field before the session and `terminals:edit` checks (interior whitespace in the name is kept); the desktop/bridge twin still checks the name only for non-emptiness after the gate and store read. Terminal `metadata` distinguishes absent from empty: `null` leaves the stored metadata unchanged, while an explicit empty string clears it (the management screen sends the trimmed string, never `null`, so clearing the field lands). A trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any read or write — session revalidation is windowed, so the door re-reads the live account directly.

### `commands::topology` (10)

- **`apply_topology_diff`** [D] — Apply a full topology diff atomically (Critical #4). Refuses warehouse `stock`/`capacity`/`lowStockThreshold` metadata that is present, numeric, and negative or non-finite with `warehouse-invalid-capacity-metadata` on every tier. A revision counter at the `i64` ceiling refuses the save whole (`Invalid`, "topology revision counter is at the i64 ceiling …; refusing to mint …") instead of wrapping the revision row negative; the live envelope is left untouched.
- **`can_save_topology`** [D] — Return whether the authenticated session can save topology changes.
- **`delete_topology_template`** [D] — Delete one template. Returns `false` when there was nothing to delete.
- **`list_topology_revisions`** [D] — ADR #46 §1/§8: one branch's deploy history, newest first, metadata only. Gated on `AUDIT_VIEW`, not `TOPOLOGY_WRITE`, and the branch must sit inside the caller's assignment (unnamed history likewise refused to branch-scoped callers).
- **`list_topology_templates`** [D] — Names of a branch's saved templates, sorted for display. Requires `topology:read` or `topology:write` for a branch inside the caller's assignment; branch-scoped callers are refused the unnamed legacy graph.
- **`load_topology`** [D] — Load the persisted topology graph. Requires `topology:read` or `topology:write` for a branch inside the caller's assignment; branch-scoped callers are refused the unnamed legacy graph.
- **`load_topology_revision`** [D] — ADR #46 §5/§7: fetch one revision's graph, to diff it or load it as a draft. Never mutates — restore-to-draft is a client-side action, and.
- **`load_topology_template`** [D] — Load one diagram template. `None` when it never existed or is unreadable. Requires `topology:read` or `topology:write` for a branch inside the caller's assignment.
- **`pin_topology_revision`** [D] — ADR #46 §4: pin or unpin one revision, exempting it from deflation. Gated on `TOPOLOGY_WRITE`, deliberately unlike its two read siblings.
- **`save_topology_template`** [D] — Save a diagram template under a branch, replacing any template of that name.

### `commands::updater` (3)

Android in-app self-updater. **Tablet-only ([T]): the module lives in `apps/mobile-tauri/src/commands/updater.rs` and no desktop command exists for it** — the desktop keeps its own updater surface (the `@tauri-apps/plugin-updater` probe behind `useVersionStatus`).

- **`check_app_update`** [T] — Query release manifest and check for available Android updates (SETTINGS_READ; a non-default custom manifest URL additionally requires SETTINGS_EDIT, as it names a new trust root for the APK URL and digest). Version comparison drops trailing zero components, so `0.0.42.0` is the same release as `0.0.42` — never offered as its own update nor read as a higher support floor. Manifest bodies over 256 KiB are refused; an untrusted, malformed-digest or impossible-size exact-ABI asset is skipped in favour of a trusted universal build — size 0 or past the 512 MiB download cap is not installable (exactly 512 MiB is), and with no installable asset a newer release reads `release_without_asset`, not up to date; updater requests honour no environment proxy.
- **`start_apk_download`** [T] — Download APK streaming with resume and SHA-256 verification (SETTINGS_EDIT). The download is hard-capped at 512 MiB even when the advertised size is unknown, a non-absolute cache directory is refused, and updater requests honour no environment proxy. An advertised total past the download cap is impossible rather than large: it is replaced by the manifest size when that is plausible (so a truncated body still keeps its resumable partial) and by unknown otherwise, with the checksum arbitrating — a complete download is never trapped resuming past its own end. A `.part` already holding the whole APK (exactly the advertised size, or any length within the cap when no size was advertised) whose SHA-256 verifies is renamed and returned without a request or a storage check; a checksum mismatch leaves it to the normal resume flow. Only one download may run at a time in the process, whatever version or file name it carries: a second concurrent call — judged after the session/permission, URL and digest checks, before the updates directory is touched — refuses `Invalid` ("An APK download is already in progress; wait for it to finish") rather than queueing or sharing the `.part` file and prune; the claim is process state released on every exit including cancellation, so a crash leaves no stale claim and the partial stays resumable. The download name must be an owned name: a `kasirmu-` stem that starts and ends alphanumeric with no empty `.`/`-`/`_` segment, so `kasirmu-.apk`, `kasirmu--universal.apk` and `kasirmu-...apk` refuse `Invalid` ("Refusing APK file name outside the updater's downloads: …").
- **`prepare_and_launch_update`** [T] — Create safety SQLite backup snapshot before installing update (SETTINGS_EDIT). The APK path must canonicalize to a non-empty regular file directly inside the updater's downloads directory under a finished owned `kasirmu-<version>-<abi>.apk` name (stem starting and ending alphanumeric, no empty `.`/`-`/`_` segment — `kasirmu-.apk` and `kasirmu--universal.apk` are not owned and refuse the same way); a directory, zero-byte file, partial, or outside path refuses `Invalid` before any snapshot is taken. It reports ready only with a snapshot this attempt wrote or an existing same-name snapshot that still validates as restorable; a missing or invalid snapshot refuses `Internal` ("the pre-update safety backup failed (…); refusing to install an update with no recovery point") — including when the snapshot writer reported no error — before the previous-version/backup-path markers are saved, so ready never arrives without a backup path over a stale marker. Snapshot pruning keeps the newest three `pre_update_<version>_<timestamp>.db` files whose version segment is a non-empty owned stem; empty- or missing-version names (`pre_update__<timestamp>.db`, `pre_update_<timestamp>.db`) are not owned, so the pruner neither deletes them nor counts them against retention, and empty-segment APK/`.part` names likewise survive the download prune.

### `commands::void` (1)

- **`void_sale_scoped`** [D+T] — Void a sale within the store resolved from a session token. Requires `sales:void`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal. Only an `active` sale can be voided: a second void, or voiding a completed/refunded sale, refuses `Validation` on `status` ("only active sales can be voided (current: …)") and leaves the row untouched; an unknown sale id refuses `NotFound`.

### `commands::workspaces` (16)

- **`archive_workspace_instance_scoped`** [D] — Archive (soft-delete) a workspace instance (admin). ADR #7. Same row-scope refusal as `update_workspace_instance_scoped`: a foreign-store or out-of-assignment row is refused `PermissionDenied` ("instance outside session scope"), a missing row still answers `NotFound`. A missing, deactivated, or trashed caller account is likewise refused `PermissionDenied` ("account is not live") before any write.
- **`create_workspace_instance_scoped`** [D] — Create a new workspace instance (admin). Permission from session. ADR #7. The requested store and type must sit inside the caller's assignment scope, refused `PermissionDenied` ("instance outside session scope") before the quota check so a tier limit cannot mask the scope refusal; global/legacy assignments pass, mirroring the read doors. The caller must be live: a missing, deactivated, or trashed session account is refused `PermissionDenied` ("account is not live") before the write-scope and quota checks.
- **`get_user_workspace_instances_scoped`** [D] — Get instance IDs assigned to a user. Permission check from session. ADR #7. A missing, deactivated, or trashed caller account is refused `PermissionDenied` ("account is not live").
- **`get_workspace_instance_scoped`** [D] — Get a single workspace instance. `is_default` reflects the session user. ADR #7. Refuses `PermissionDenied` ("account is not live") when the session's account row is missing, deactivated, or trashed (`deleted_at` set, `is_active` never cleared) — session revalidation is windowed, so the get door re-reads the live account like the listings — and `PermissionDenied` ("instance outside session scope") when the instance is in another store, outside the caller's assignment scope, or of a type the subscription tier does not allow; the tier check verifies the subscription (clock-rollback and signature) and an absent subscription row defaults to Free.
- **`list_all_workspaces_scoped`** [D+T] — List all workspace types resolved from a session token. ADR #7. Deliberately not entitlement-filtered: this is the type catalogue (key/name/description/icon, no instances) the staff screens use to name and edit scopes for downgraded or not-yet-entitled types; entitlement is enforced where instances are listed, fetched, created, or entered. A missing, deactivated, or trashed caller account is refused `PermissionDenied` ("account is not live").
- **`list_workspace_screens`** [D+T] — List screens (nav items) for a workspace type during boot/workspace picking. The picker-ticket holder must be live (missing: `PermissionDenied` "picker session user no longer exists"; deactivated or trashed: `PermissionDenied` "account is not live") and, when it carries `user_location_access` rows, the named store must be among them.
- **`list_workspace_screens_scoped`** [D] — List screens for a workspace type from the store-scoped database. ADR #7. The session account must be live: a missing, deactivated, or trashed account is refused `PermissionDenied` ("account is not live") before the store database is resolved.
- **`list_workspaces`** [D+T] — List workspace instances for the pre-session workspace picker. Tier-disallowed types are filtered out (not greyed out), matching the scoped listings and session creation, on every listing path including the primary-location fallback. The ticket holder must be on the live roster — a missing account is refused `PermissionDenied` ("picker session user no longer exists") and a deactivated or trashed (`deleted_at` set, `is_active` never cleared) account `PermissionDenied` ("account is not live"), before any read-repair write — the listing keys on the account-row role, and assignment scope-filtering runs before any read-repair write so out-of-scope rows are never written by the caller.
- **`list_workspaces_for_store_scoped`** [D] — List workspace instances in an explicitly named store for the session user. Requires `terminals:read` (role re-derived from the account row, so a demoted session cannot ride its cached role); the caller's assignment scope and workspace-type grants still filter the result. A missing, deactivated, or trashed session account is refused `PermissionDenied` ("account is not live").
- **`list_workspaces_scoped`** [D] — List workspace instances accessible to the session user within their store. ADR #7. Listings key on the live account-row role (a demoted session's cached role does not ride), and a missing, deactivated, or trashed session account is refused `PermissionDenied` ("account is not live") — session revalidation is windowed, so the listing re-reads the live account directly.
- **`recover_workspace_instances_scoped`** [D] — Recover `QuotaSuspended` workspace instances after a tier upgrade. ADR #5 Phase 3b. A missing, deactivated, or trashed caller account is refused `PermissionDenied` ("account is not live") before the permission and target-scope checks.
- **`resolve_boot_store`** [D+T] — Resolve the active store and instance from device binding. With no device id available (no caller id and no `COMPUTERNAME`/`HOSTNAME`), resolves to the primary store unbound instead of erroring. A bound instance row that is missing from the bound store's database, or present there but belonging to another store, likewise falls back to the primary store; any other read failure refuses instead of silently re-pinning the device.
- **`set_user_workspace_instances_scoped`** [D] — Replace all instance assignments for a user. Caller permission from session. ADR #7. Every named instance must belong to the session store and sit inside the caller's assignment scope, refused `PermissionDenied` ("instance outside session scope") before any membership row is touched, so a caller cannot grant membership outside their own scope; a missing instance keeps its named `Invalid` ("unknown workspace instance: {id}") refusal, also before the prior assignment is replaced. A missing, deactivated, or trashed caller account is refused `PermissionDenied` ("account is not live").
- **`suspend_surplus_workspace_instances_scoped`** [D] — Suspend surplus workspace instances after a tier downgrade. ADR #5 Phase 3c. A missing, deactivated, or trashed caller account is refused `PermissionDenied` ("account is not live") before the permission and target-scope checks.
- **`update_workspace_instance_scoped`** [D] — Update the editable fields of a workspace instance (admin). ADR #7. The named row must belong to the session store and sit inside the caller's assignment scope, refused `PermissionDenied` ("instance outside session scope"); a missing row still answers `NotFound`, and an in-scope archived row keeps its existing update behaviour. The caller must be live: a missing, deactivated, or trashed session account is refused `PermissionDenied` ("account is not live") before the row-scope check and any write.
- **`write_off_receivable_scoped`** [D+T] — Write off a receivable (forgive the remaining balance) — a money-destruction action, terminal and audited. ADR #7. Requires `receivables:writeoff`; a trashed-but-active caller account is refused `PermissionDenied` ("account is not live") after the permission check, before any write — session revalidation is windowed, so the door re-reads the live account directly. Nothing is persisted on refusal.



---

## Names this page deliberately does not list

Everything removed from the module sections above is here. None of these names can be
invoked today; each line says what to call instead or where the real function lives.
Re-derive the whole set with `python3.12 .agents/skills/docs-auditor/scripts/check-api-surface.py --full`.

### Retired unscoped twins (100 names)

The ADR #7 convention's legacy half. Each row's unscoped name was deleted from both
clients; **the callable surface is the `_scoped` twin of the same name, which has its own
row above.** No name in this table is a defined or registered command under `apps/`
(comments and tests may still mention the retired names).

| Module | Retired unscoped names (`_scoped` twin is the callable one) |
|---|---|
| `commands::exchange_rates` | `create_exchange_rate` |
| `commands::branding` | `set_brand_logo_path`, `set_brand_primary_colour`, `set_brand_store_name` |
| `commands::bundles` | `create_bundle`, `delete_bundle`, `get_bundle`, `list_bundles`, `lookup_bundle_by_sku`, `update_bundle` |
| `commands::gift_cards` | `freeze_gift_card`, `get_gift_card`, `get_gift_card_balance`, `issue_gift_card`, `list_gift_cards`, `redeem_gift_card`, `top_up_gift_card`, `unfreeze_gift_card` |
| `commands::hardware` | `open_cash_drawer`, `print_receipt`, `print_sales_receipt` |
| `commands::history` | `export_daily_summary`, `export_eod_report`, `export_sales_by_hour`, `get_sale`, `list_sales` |
| `commands::offline` | `delete_offline_item`, `enqueue_offline`, `list_all_offline`, `list_pending_offline`, `list_remote_failures`, `pending_offline_count`, `requeue_remote_failure`, `retry_offline_sync` |
| `commands::product_variants` | `create_product_variant`, `delete_product_variant`, `get_product_variant`, `list_product_variants`, `update_product_variant` |
| `commands::products` | `adjust_stock`, `create_product`, `delete_product`, `get_product_track_serial`, `get_product_track_serial_batch`, `list_products`, `list_warehouse_products`, `lookup_product_by_sku`, `record_product_search`, `update_product` |
| `commands::promotions` | `apply_promotion`, `create_promotion`, `delete_promotion`, `get_promotion`, `get_sale_promotions`, `list_promotions`, `update_promotion` |
| `commands::purchasing` | `create_purchase_order`, `create_supplier`, `get_purchase_order`, `get_supplier`, `list_purchase_orders`, `list_suppliers`, `receive_purchase_order`, `update_po_status`, `update_supplier` |
| `commands::settings` | `get_credit_settings`, `get_receipt_settings`, `get_store_settings`, `list_credit_sales`, `set_credit_settings`, `set_receipt_settings`, `set_store_settings`, `settle_credit` |
| `commands::sync` | `get_sync_plan`, `get_sync_settings`, `pending_sync_count`, `request_sync_token`, `sync_pull`, `sync_run`, `update_sync_settings` |
| `commands::tables` | `assign_table_order`, `create_table`, `delete_table`, `get_table`, `list_sections`, `list_tables`, `release_table`, `update_table`, `update_table_status` |
| `commands::terminals` | `delete_terminal`, `delete_terminal_override`, `get_terminal`, `list_terminal_overrides`, `list_terminals`, `ping_terminal`, `register_terminal`, `set_terminal_override`, `update_terminal` |
| `commands::locations` | `get_primary_location` |
| `commands::pos` | `get_cart_deduction_location` |

### Documented as non-commands before, moved here (8 names)

These rows used to sit in the module sections with a `[not an IPC command]` marker. They
are real code at the wrong layer, kept because callers exist for them.

| Name | What it actually is |
|---|---|
| `create_kds_order_from_sale` | Service method in `kasirmu_core::db`; the command is `create_kds_order_from_sale_scoped` |
| `get_kds_order` | Service method in `kasirmu_core::db`; the command is `get_kds_order_scoped` |
| `get_kds_queue` | Service method in `kasirmu_core::db`; the command is `get_kds_queue_scoped` |
| `list_kds_orders` | Service method in `kasirmu_core::db`; the command is `list_kds_orders_scoped` |
| `update_kds_status` | Service method in `kasirmu_core::db`; the command is `update_kds_status_scoped` |
| `settings_changed_sink` | A plain helper at `apps/desktop-tauri/src/commands/sync.rs:69`, wired at `:152`; its no-op command twin was retired in gate-debt slice 3 |
| `rotate_encryption_key` | Retired by `a32b13aaa` ("drop the ungated rotate_encryption_key command"); the command is `rotate_encryption_key_scoped` at `apps/desktop-tauri/src/commands/security.rs:57` |
| `recover_pending_topology_apply_at_startup` | An internal startup routine, not a `#[command]`, and it has no `_scoped` twin either |

### Retired by a rename, with no unscoped twin (3 names)

| Retired name | Replacement |
|---|---|
| `complete_setup` | `provision_device` (ADR #56 §2.2) — one idempotent transaction instead of a preset write |
| `dismiss_setup_wizard` | `provision_device` — the wizard's dismissal is a first-run state, not a separate command |
| `get_setup_status` | `get_first_run_state` (ADR #56 §2.1) — a state, not the retired boolean |

### Defined but in no handler (0 names)

Both shells pin defined = registered shell-wide
(`drift_pin_every_defined_command_is_registered` in each shell's
`registration_gate_tests.rs`), so no annotated `#[tauri::command]` can sit
outside a `generate_handler!` list: a dead door must be registered gated or
deleted. The last such doors — mobile `adjust_stock`/`list_products` and both
shells' unscoped `create_exchange_rate` — were deleted 2026-12-31 and are
listed under Retired unscoped twins above.

---

> last audited 08-12-26 by docs-auditor

