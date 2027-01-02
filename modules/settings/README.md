<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) ·
     Re-audit opened by the same gate-scope change as the sibling module pages.
     · MINOR: the MSL-5 paragraph's self-check was unusable as written. It said "every reference
     to `SettingsRepository` / `SettingsService` outside this crate is a doc comment, measured
     untruncated at the time this was written" and told the reader to re-run
     `git grep -n "SettingsService" -- .`. Run today that command returns NOTHING outside the
     crate, which a reader takes as the sentence being wrong. Measured 2026-12-09:
     `SettingsRepository` has exactly one hit outside the crate and it IS a doc comment
     (`crates/kasirmu-core/src/db/mod.rs:210` dead-ref: ok: that line is a doc comment that only
     NAMES SettingsRepository, so it defines no symbol to grade against); `SettingsService` has
     none at all. Both counts are
     now stated, so the published command either reproduces them or shows a real change.
     · Same anchoring defect as the sales page: `platform/startup/src/lib.rs:154` is correct
     (`k.register(Box::new(modules_settings::SettingsModule::new()))?`) but the line's backticked
     anchors were `SettingsRepository`/`SettingsService`, which are not in that file at all — so
     the checker reported SYMBOL-GONE for a coordinate that is exactly right.
     · VERIFIED AND LEFT ALONE: the three hooks are stubs with the quoted log strings
     (`modules/settings/src/lib.rs:88-104`, the `on_load`/`on_start`/`on_stop` stubs); there is genuinely no tests/ directory in this crate
     (its absence is the point, so no path is cited); MSL-5's credential arm is now CLOSED —
     `set_refuses_every_deny_listed_credential_key`
     (`modules/settings/src/repository_tests.rs:74`) pins refusal on write and read; the funnel guard is
     `Settings::cleartext_credential_refusal` (`platform/core/src/settings/raw.rs:771`); every
     §Currently Owns path resolves; manifest.json matches the table.
     · NOT re-measured: whether any caller reaches the mirror's setters at runtime. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Full re-audit; the 2026-10-08 + 2026-07-22 (with 31-08 and 12-09 extensions) stamps are retained as original evidence below. · Every claim re-verified against the tree: all §Currently Owns paths resolve; `modules/settings/manifest.json` matches; the kernel registration is at `platform/startup/src/lib.rs:154` as the README states; the three hooks are stubs with matching log strings; there is genuinely no `modules/settings/tests/boundary_contract.rs`; and the MSL-5 hazard note is exact — a tree-wide untruncated grep for `SettingsService`/`SettingsRepository` returns, outside the crate, only doc comments (`crates/kasirmu-core/src/db/mod.rs:207`), the hazard is pinned by `known_hazard_set_writes_a_deny_listed_credential_in_cleartext` (`modules/settings/src/repository_tests.rs:87`), the guard funnel `platform_core::settings::Settings::set_tracked` + `cleartext_credential_refusal` exists, and the deny list lives in `platform/core/src/settings/keys.rs`. · NOT re-measured: the runtime behaviour of the (unwired) settings mirror.  dead-ref: ok: superseded stamp quotes this coordinate without its symbol; the anchored form is in the body below. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:

  [Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · Supersedes the 2026-07-22 marker below, kept verbatim. Repaired: the transitional-boundary paragraph cited the kernel registration at `platform/startup/src/lib.rs:97`; the registration is at **:127** (line 97 is `init_cache`). The paragraph's substantive claim — that the module is wired while the repository/service mirror's setters are called by nobody, and that no `tests/boundary_contract.rs` pins them — was re-verified and still holds. · Repaired against branch 0.0.41.]

  [Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings, 1 low-severity observe) · all owned paths verified: crates/kasirmu-core/src/settings.rs + db/settings.rs, commands/{settings,setup,sync}.rs, features/{settings,setup}, api/settings.ts, shared-ui/locales/settings.ftl; modules/settings/src/lib.rs has SettingsModule; manifest deps [] match · observe: Overview says settings owns "currency/exchange rate configuration" while modules/currency owns the ISO table + rates — a doc overlap (settings = default-currency config, currency = table/rates), not a false claim · Kernel API matches · RE-AUDITED 31-08 by docs-auditor: manifest.json re-verified (id settings, v1.0.0, deps [], perms view/edit); on_load/on_start/on_stop are stubs (log + "future phases will register handlers") — Lifecycle corrected (previously implied they validate/prepare/clean up); crate has repository.rs/service.rs (SettingsRepository/SettingsService) NOT wired into runtime and NOT parity-tested (no tests/boundary_contract.rs); · EXTENDED 12-09-26: the "NOT wired" half was imprecise — the MODULE is registered (platform/startup/src/lib.rs:97); what has no production caller is the mirror's setters, and be1d42003 pinned that door as a known hazard (MSL-5), which this page did not mention at all until now; the currency-ownership observe (settings = default-currency config, currency = ISO table/rates) still holds; normalized footer]
-->

# Settings Module

**Status:** Active (Phase 2.6 — Proof of Concept)

## Overview

The Settings module owns the store configuration vertical. It handles store name/address/tax ID, receipt formatting options, feature flag management, currency/exchange rate configuration, sync settings, and the setup wizard state.

## Module Info

| Field        | Value            |
|--------------|------------------|
| ID           | `settings`       |
| Version      | `1.0.0`          |
| Dependencies | `[]`             |
| Permissions  | `settings:view`, `settings:edit` |

## Currently Owns

- **Backend** — Settings CRUD and feature flags (`crates/kasirmu-core/src/settings.rs`, `crates/kasirmu-core/src/db/settings.rs`). Currencies and exchange rates are **not** here — `modules/currency` owns them (`CurrencyRepository`); `kasirmu-core` has no exchange-rate method since the 2026-09-28 deletion.
- **Commands** — Settings, setup, and sync Tauri commands (`apps/desktop-tauri/src/commands/settings.rs`, `apps/desktop-tauri/src/commands/setup.rs`, `apps/desktop-tauri/src/commands/sync.rs`)
- **Frontend** — Settings and setup wizard screens (`ui/src/features/settings/`, `ui/src/features/setup/`)
- **API** — TypeScript API client (`ui/src/api/settings.ts`)
- **Locale** — Fluent translation strings (`shared-ui/locales/settings.ftl`)

In the current phase the runtime settings path still runs through the files above (notably `crates/kasirmu-core/src/settings.rs` and `db/settings.rs`). The crate now also carries a mirror — `repository.rs` (`SettingsRepository`) and `service.rs` (`SettingsService`). Precision, because the two halves are in different states: the **module** is wired (`k.register(Box::new(modules_settings::SettingsModule::new()))?` at `platform/startup/src/lib.rs:154`), while the **mirror's setters are called by nobody** — every reference to `SettingsRepository` / `SettingsService` outside this crate is a doc comment. Measured untruncated 2026-12-09: `SettingsRepository` has exactly one hit outside the crate and it is a doc comment (`crates/kasirmu-core/src/db/mod.rs:210`); `SettingsService` has none at all. Unlike tax/inventory there is also no `tests/boundary_contract.rs` pinning them. A subsequent phase will move the implementation fully into `modules/settings/`.

### The mirror's write door is partly guarded (MSL-5)

`SettingsRepository::set`/`get` and `SettingsService::set` refuse deny-listed
credential keys before touching the table, asking platform-core's
`is_secret_setting_key` through the kasirmu-core re-export — the deny list
(`platform/core/src/settings/keys.rs`) is never copied here, and near-miss
spellings fold onto it. The funnel's exact-spelling `smtp_config` cleartext
exception is deliberately not replicated, so this door is stricter there. The scoped spelling of a credential (`smtp_config:{tenant}`, the per-tenant form the cloud API writes) refuses on both doors too — the base before the first colon is asked of the same predicate, value never named; ordinary scoped keys pass. Pinned by `scoped_credential_names_refuse_on_both_doors`. Both doors also refuse the hardware attestation token `hardware.token` — folded and scoped spellings included — as `Validation` on `key`, value never named: it is a cleartext credential the licence server mints and the bridge presents back on every status check, yet it sits on neither the secret deny list nor the non-exportable device list, so the mirror names it explicitly instead of asking `is_secret_setting_key`. Pinned by `hardware_token_refuses_on_both_mirror_doors`.
The write door also asks the canonical typed-value and bounds gate
(`Settings::validated_value` through kasirmu-core, the same question the
tracked funnel and the sync receiving door ask) and stores the
canonicalised value it returns, so a planted `currency.default`, negative
`credit.max_limit`, unknown `tax.rounding_mode`, or out-of-bounds
key/value refuses here exactly as there; the synthetic terminal id names
this door for the validation question only and stamps no delta. Pinned by
`set_asks_the_canonical_typed_and_bounds_gate`. The read door asks the same gate for the ten typed keys: a corrupt seeded row (negative `credit.max_limit`, garbage `currency.default`, unknown `tax.rounding_mode`) refuses `Validation` on `value` instead of presenting a value no write door would have admitted, and a valid non-canonical spelling reads canonicalised; an absent typed key stays `None` and ordinary keys read verbatim. Pinned by `get_refuses_corrupt_typed_rows_seeded_by_another_door`. The row carries the
canonical local-write origin stamp (write instant + the `sync_terminal_id`
as the canonical reader `get_sync_terminal_id` reads it — Unicode-trimmed;
a stored identity no reader can read, non-text or TEXT-typed invalid UTF-8,
a whitespace-only or absent identity, and an identity longer than the canonical typed/bounds gate admits as a value (the same bound, asked through `canonical_value` here and `settings_bounds_refusal` in platform-core `Settings::set`, so an oversized identity is never copied into every stamp) stamp unpaired (empty), never
corrupt bytes or a padded pseudo-terminal), so an older remote write
cannot overwrite it and an overwrite never keeps the previous writer's
origin; a pre-origin-stamp table degrades to the unstamped write. Pinned by
`set_stamps_unpaired_when_stored_terminal_identity_is_not_text`, `set_stamps_unpaired_when_stored_terminal_identity_is_oversized`, `origin_lww_set_stamps_unpaired_when_stored_terminal_identity_is_oversized`, and
`set_stamps_the_identity_the_canonical_reader_reads`. The stamp is taken with the write lock held, never before `BEGIN IMMEDIATE`, so a write queued behind a rival writer does not age while it waits and lose last-writer-wins to a remote edit stamped during the wait. Pinned by `set_stamps_after_the_write_lock_wait_not_before_it`.
Pinned by `set_refuses_every_deny_listed_credential_key` and
`get_refuses_deny_listed_credential_key_even_if_row_exists` in
`src/repository_tests.rs`.

Both doors also refuse a case variant of a typed key before touching the table (`SettingsRepository::get`/`set`, and `SettingsService::get`/`set` through them): `currency.default`, `store.default_currency`, `rate_sync.base_currency`, `credit.max_limit`, `credit.reminder_interval`, `receipt.margin_top`/`_bottom`/`_left`/`_right`, and `tax.rounding_mode` are matched by exact spelling by the typed-value gate and every canonical reader, so a variant such as `CREDIT.MAX_LIMIT` would land as a distinct row that silently never takes effect. It refuses `Validation` on `key` naming the canonical spelling — on read too, even if a variant row already exists. Exact spellings and case variants of ordinary keys are unaffected. Pinned by `typed_key_case_variants_refuse_on_both_doors`. The canonical gate refuses them too: `Settings::validated_value` itself answers `Validation` on `key` ("settings key {key:?} is a case variant of the typed setting {canonical} — use the exact spelling"), so no caller of that gate — tracked funnel, sync receiving door, kasirpkg import, bridge generic write, or this mirror — can store a variant (ingest-policy callers warn-and-skip instead). Pinned by `validated_value_refuses_case_variants_of_typed_keys`.

The write door also refuses manager-owned keys — folded `local_api.*`, `lan_server.*`, `lan_client.*` (the tablet pairing family: `server_addr` is where the tablet dials and presents its Noise identity), and the audit-sweep marker `audit.retention_sweep_active` — asking platform-core's `manager_owned_key_refusal` exactly as the generic doors on both shells do, after `validate_key` so a manager-owned credential keeps the credential refusal: `Validation` on `key`, "{key} is managed by the dedicated controls — use those". Reads of manager-owned keys are unaffected, except `lan_client.noise_static`, which is also on the credential deny list and refuses on read; `lan_client.server_addr` stays readable. Pinned by `set_refuses_manager_owned_keys_but_get_still_reads_them` and `lan_client_pairing_keys_refuse_on_the_mirror`.

The write door also refuses device-identity keys (`sync_terminal_id`, `machine_id`, `hardware_fingerprint`, asking platform-core's `device_base`) — scoped spellings included (`machine_id:{tenant}` and its twins refuse by asking `device_base` about the base before the first colon, while reads still answer; pinned by `set_refuses_scoped_device_identity_names_but_get_still_reads`) and peer-named hazard keys (`sync_server_url`, `pg_sync.*`, report/cloud-export destinations, and the revocation/attestation key families, asking `is_peer_named_hazard_key`) — scoped spellings included (the base before the first colon is asked the same predicate, so `sync_server_url:{tenant}`/`report_schedule:{tenant}` refuse while reads still answer, and a scoped credit name does not inherit the exact typed-key exemption; pinned by `set_refuses_scoped_peer_named_hazard_names_but_get_still_reads`) as `Validation` on `key`: with no permission check on this door its caller is untrusted-equivalent, so it must not re-identity the install or plant a sync/report destination. Reads are unaffected, and the typed credit keys (`credit.max_limit`, `credit.reminder_interval`) stay writable under the typed gate despite the `credit.` hazard prefix. Pinned by `set_refuses_device_identity_keys_but_get_still_reads_them` and `set_refuses_peer_named_hazard_keys_but_typed_credit_still_writes`. The write door also refuses the API token-revocation record `auth.token_revocations` (folded, so case variants refuse too) as `Validation` on `key`: no canonical predicate names it, and one empty write through this unpermissioned door would un-revoke every token. Reads are unaffected. The write door also refuses audit-owned security state — `audit.chain.anchor`, `audit.chain.head.v1`, and the rate-limiter accounting `audit.rate_limit.count`/`window_start`/`dropped_total`/`gap_window` (folded, so case variants refuse too) — as `Validation` on `key`: no canonical predicate names them, and one write through this unpermissioned door could re-anchor chain verification, decapitate the head checkpoint, or saturate/falsify the audit rate limiter. Reads are unaffected. Mirror-only, like the revocation record above. Pinned by `set_refuses_audit_owned_security_state_but_get_still_reads_it`. This guards the mirror only — whether the live generic/sync/package settings doors refuse rewriting the record is unverified, so this does not establish install-wide protection. Pinned by `set_refuses_token_revocation_record_but_get_still_reads_it`.

The write door also refuses the persisted sync vector clock `sync.clock.counter` (folded, so case variants refuse too) as `Validation` on `key`: no canonical predicate names it — it is not a credential, manager-owned, device identity, or a peer-named hazard — and one rewound write through this unpermissioned door would make the server classify every later push from this terminal as stale, silently stopping conflict detection, while planted garbage degrades the terminal to unstamped pushes. Reads are unaffected; a counter is not a credential, and near-miss keys such as `sync.clock.counter_note` stay writable. Mirror-only, like the revocation record above. Pinned by `set_refuses_sync_clock_counter_but_get_still_reads_it`.

The write door also asks the table-capacity question (`Settings::settings_capacity_refusal`, inside a `BEGIN IMMEDIATE` write transaction on the canonical value, exactly as the tracked funnel asks it — the write lock is held before the capacity scan reads, so concurrent writers serialise instead of failing busy-snapshot on a deferred read-to-write upgrade (pinned by `set_holds_the_write_lock_before_its_capacity_scan`)): growth past 8192 keys, 2048 keys in one namespace, or 16 MiB total refuses `Validation` on `value` with nothing written, while overwriting an existing row still lands under the key/namespace caps (a byte-growing overwrite past 16 MiB still refuses); a capacity-scan storage failure surfaces as `Db`, never as a validation refusal. Pinned by `set_asks_the_table_capacity_gate`.

The write door also refuses feature-flag rows (`feature.<kebab-name>`, folded like the revocation record): the dedicated feature doors gate toggles behind `settings:edit`, run disable-safety guards, cascade dependencies, and drive kernel module lifecycle, and the stored registry loads verbatim at startup — this door does none of that, so it must not toggle a feature either. Reads are unaffected; flags are not credentials. Pinned by `set_refuses_feature_flag_rows_but_get_still_reads_them`. The write door also refuses updater-owned rows (`updater.*`, folded): `updater.verified_apk` is the APK name+digest vouch and `updater.previous_version`/`updater.last_backup_path` the rollback markers, so the mirror must not vouch for an unverified APK or falsify the recovery point; reads are unaffected. Pinned by `set_refuses_updater_owned_rows_but_get_still_reads_them`.

Still unguarded: no `settings:edit` permission check (the permission this
module's own manifest declares), no `IngestPolicy`, and no delta-ledger
entry — so the write never reaches the DB-08 delta ledger. When this mirror is
wired in, writes go through the funnel,
`platform_core::settings::Settings::set_tracked`, for those arms. Until
then the door is latent, not live — re-run
`git grep -n "SettingsService" -- .` rather than trusting this sentence.

## Lifecycle

The module implements `foundation::contracts::Module`. Its lifecycle hooks are currently **stubs** — each logs a message and returns `Ok(())`; none touch the database or event bus yet:

1. **`on_load`** — logs "validating configuration" (a future phase will register event handlers to react to setting changes)
2. **`on_start`** — logs "ready to manage configuration"
3. **`on_stop`** — logs "cleaning up"

## Registration

Registered with the kernel during application setup:

```rust
use modules_settings::SettingsModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(SettingsModule::new()))?;
kernel.load_all()?;
kernel.start_all()?;
```

## Manifest

```json
{
  "id": "settings",
  "name": "Settings",
  "version": "1.0.0",
  "dependencies": [],
  "permissions": ["settings:view", "settings:edit"]
}
```

> Extended 12-09-26 with the MSL-5 hazard note above.

> last audited 09-12-26 by docs-auditor
