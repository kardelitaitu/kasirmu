---
num: 51
area: settings
title: ADR #51: Sealed Settings Ingest Policy — One Funnel for Every Untrusted Settings Lane
status: Accepted (2026-09-11)
---

<!-- Audited — full stamp history: docs/records/audits/decisions-2026-09-11-adr51-sealed-settings-ingest-policy-audit-stamps.md -->

# ADR #51: Sealed Settings Ingest Policy

**Status:** Accepted (2026-09-11) · branch `0.0.37`. Built across `172f7fe3c` (sealed policy +
accessors), `531fd6cd5` (re-export and refusal tests), `3350c6d21` (sync ingest and egress), `a0b8af03d`
(`oz-core` facade delegation), `c92600caf` (tablet egress gate), `5096169a5` (both package lanes).

**Amendment 2026-12-26 — settings rows are bounded at the funnels
(`30cb1371c`).** The namespace stays open; the rows do not. Caps: key
128 B with a `[A-Za-z0-9._:-]` charset, value 64 KiB (`store.logo`
keeps a 2 MiB allowance), 8192 keys total, 2048 keys per namespace,
16 MiB total. Refusal is growth-only, so an existing over-cap row can
always shrink. Enforcement sits at the shared funnels —
`Settings::validated_value` for key/value shape (IPC tracked doors and
the sync receiving door) and the policy/tracked writers for count and
total, with per-item skip in policy ingest — so IPC, `.kasirpkg`
import (`PortablePackage` now refuses destination-bearing keys like
`RemoteSync`), and sync ingest answer the same. Typed local setters
writing code-named keys through `Settings::set` are exempt: internal
rows (CRL cache, licence payloads) may legitimately exceed the generic
value cap and no untrusted lane reaches that door. The generic
caller-named `set_setting` IPC door was deleted (`1244da16d`); writes
go through the scoped/typed doors this record governs.

**Amendment 2026-12-29 — the policy funnel gates the typed value
(`33640cd58`).** `Settings::set_with_policy` under a filtering policy
(`PortablePackage`, `RemoteSync`) now also runs
`Settings::validated_value` on every key the policy admits: the
canonical value is what the bounds/capacity checks and the write see,
and a typed refusal is the same warn-and-skip `Ok(false)` as a policy
refusal (key and policy named, never the value; the batch continues).
Policy-refused hazard keys are never asked, so their refusal semantics
and ordering are unchanged, and `TrustedLocal` is unchanged. This
closes the bridge package-import twin of the CLI typed-settings gap:
the CLI import's door-local ask is now defence in depth with identical
semantics rather than the only barrier, and every untrusted lane
inherits the gate from the funnel instead of re-asking at its door.

**Amendment 2026-12-29 (stamped twin) — the stamped funnel gates it too
(`a45fe36e5`).** That amendment covered `set_with_policy` only; its
stamped twin `Settings::set_with_policy_and_stamp` checked the key,
bounds and capacity but not the typed value, so the sync receiving
door still admitted values the readers cannot use. Both funnels now
share one `policy_gated_value` definition: under a filtering policy a
typed refusal is `Ok(false)`, writes nothing, and does not advance
the stored stamp; `TrustedLocal` is unchanged and hazard keys still
refuse at `admits` first, keeping that ordering.

**Amendment 2026-12-29 (typed-value key set) (`595799896`).**
`Settings::validated_value` refuses a negative or non-integer value — and
canonicalises padded/`+`-signed spellings — for `credit.max_limit`, the
four `receipt.margin_*` keys, and `credit.reminder_interval`, the keys
whose readers fold a planted negative to a default (0 mm / 24 h) or, for
the credit ceiling, would read it as no limit. The typed setters refuse
negatives outright and write nothing; the margin/reminder readers fold a
stored negative to their default, while a planted negative
`credit.max_limit` still reads back and only the write doors refuse it.

**Amendment 2026-12-30 — the stamped funnel enforces the canonical origin stamp (`1033bf028`).** `Settings::set_with_policy_and_stamp` refuses a `created_at` that is not exactly the canonical UTC millisecond shape (`%Y-%m-%dT%H:%M:%S%.3fZ`, a real calendar instant) with the same warn-and-skip `Ok(false)` as a policy refusal, checked after `admits` so hazard keys keep their ordering. A stored non-canonical stamp is treated as unstamped, so the next canonical write heals a poisoned row instead of losing to it forever; a shape-canonical but calendrically impossible stored stamp still defends its row, as only the incoming check can judge that.

## Context

Settings rows reach the `settings` table from four lanes: the app itself, the `.ozpkg` package lane (CLI
and desktop bridge), and sync in both directions. Each lane used to decide for itself. The bridge
carried its own copy of a deny list plus a prefix rule; the CLI called the shared predicate only, so
`local_api.enabled` and `lan_server.bind` travelled in its packages while the GUI dropped them
(`platform/core/src/settings/raw.rs:460-475`); and sync ingest applied any key the server sent,
unchecked, until `3350c6d21`.

The threat model, stated because the repo documents none: sync is device to device, nothing in
`transport` or `sync_api` signs or MACs an item, so the sender is not an authority (`raw.rs:389-396`),
and the sync store accepts any action string opaquely. This policy is **not** a defence against an
attacker who can inject; it is a defence against a package or a peer writing a key it has no business
writing — `machine_id`, `sync_terminal_id`, `hardware_fingerprint`
(`platform/core/src/settings/keys.rs:244-255`), device identity and the license server's
one-trial-per-device lock — plus the manager-owned prefixes. Refusing on egress also stops a cleartext
credential from LEAVING the device, the half that matters, since the ingest side already refuses on
arrival.

## Decision

One sealed policy, one funnel, no constructible bypass (`platform/core/src/settings/raw.rs:361-481`).
`enum IngestPolicy { TrustedLocal, PortablePackage, RemoteSync }` is sealed by a module-private
`sealed::Sealed`, so no lane can implement the trait for its own type, and there is deliberately no
`AllowAll` variant: skipping the filter is UNWRITABLE rather than merely unreviewed. `trait
IngestPolicyKind` gives `admits(&self, key: &str) -> bool` and `label(&self) -> &'static str` returning
`trusted_local`, `portable_package` or `remote_sync`; `is_manager_owned_key` is true for keys starting
with `local_api.` or `lan_server.`.

- `Settings::load_exportable` returns only the rows a portable package may carry.
  `Settings::set_with_policy` returns `Ok(bool)` where `false` is a refusal with nothing written and an
  `Err` is a SQL failure — the two are never collapsed. `Settings::set_batch_with_policy` takes a
  `&rusqlite::Transaction`, because a lane already owning one must not nest, and needs the `Copy` bound
  because a loop body consumes a non-`Copy` `impl Trait`.

- **Amendment (2026-12-28):** both untrusted lanes first refuse blank, padded, interior-whitespace, and control-bearing keys, never trimming them; `TrustedLocal` remains exempt. Subject to that exact-spelling check, both untrusted lanes admit the negation of `is_non_exportable_setting_key(key) ||
  is_manager_owned_key(key)` — ONE rule, so the lanes cannot drift the way the two hand-copied shell lists
  did. Refusal is a `tracing::warn!` carrying the key and the policy label and NEVER the value, with no
  counter and no abort; the batch continues, on the precedent of the unsupported-action arm in `queue.rs`.

## Invariants — the point of this record

Each was found by a worker refuting a premise, not by the design being obvious. **`load_all` stays
UNFILTERED, on purpose.** It backs `Settings::load_features` and `prune_stale_features`
(`crates/kasirmu-core/src/settings.rs:796`, `:814`), and feature rows are ordinary settings rows, so
filtering it would re-type a general-purpose whole-table read as an egress read and silently break
feature pruning. Portable egress is expressed by `load_exportable` and NEVER by narrowing `load_all`;
the reasoning is in the accessor's own doc comment (`raw.rs:60-66`).

**The facade delegates, so lanes never import `platform_core` directly.**
`crates/kasirmu-core/src/settings.rs` re-exports the policy (`:33`) and delegates all three accessors (`:75`,
`:85`, `:103`). The delegation was MISSING for a whole wave: `172f7fe3c` re-exported the types and told
every lane to go through `oz_core` without delegating the methods, and `platform/sync` has no
`platform-core` edge — which is why two lanes had to gate on `admits()` behind one named boundary
instead (`queue.rs:54`, `crates/kasirmu-cli/src/commands/kasirpkg.rs:52`). Landed in `a0b8af03d`.

**There is no read-only accessor, so the read-only question uses the predicate.** `settings_change_of`
(`queue.rs:747-759`) must ask whether a key was applied without writing anything, so it gates on
`admits()` — the SAME predicate the accessor applies, which is why the two cannot disagree. Without it a
refused key would still publish `SettingsUpdated` and tell the UI to refetch a value deliberately not
written.

**The bridge egress gate deliberately does NOT call `set_with_policy`.** That is a write, and the
enqueue path does not write settings — it queues an item for a later push
(`crates/kasirmu-bridge/src/settings.rs:440-468`). Calling the accessor there would persist a value as a side
effect of deciding whether to replicate it, and would move the write from the store database into the
global one.

## Accepted losses

- RemoteSync refusal strands device-to-device replication of `smtp_config`, which today ships a user-typed
  SMTP password as plaintext JSON to every pulling terminal: a second install no longer receives an SMTP
  password it needs. That is the intended outcome.

- A package exported by an OLDER build may legitimately contain a key the new import refuses, so restoring
  an old file now skips those rows with a warning: `local_api.enabled`, `local_api.port`,
  `local_api.store_id`, `lan_server.bind` (`crates/kasirmu-cli/src/commands/kasirpkg_tests.rs:46-51`).

- No ordinary setting is caught: `store.name`, `currency.default`, `receipt.footer`,
  `brand.primary_colour`, `ui.locale` and `tax.rounding_mode` are asserted to still travel and still
  restore (`kasirpkg_tests.rs:335-345`, `:365-376`; `crates/kasirmu-bridge/src/settings_tests.rs:873-889`).

- The CLI starts refusing four keys its own older packages carried — a behaviour change in a tool, not
  only a library.

## What this does not do

- **It does not make a backup safe.** `kasir backup` / `kasir restore` (`crates/kasirmu-cli/src/commands/backup.rs`)
  and the bridge `create_backup` (`crates/kasirmu-bridge/src/data.rs:302`) copy the WHOLE SQLite file with no
  policy at all, so a `.db` still carries `machine_id` and every credential — by design, documented in
  `crates/kasirmu-cli/README.md`. Filtering the package lane does not narrow that door.

- **It does not fix confidentiality of anything at rest.** Encryption binds to the typed setter
  (`platform/core/src/settings/typed.rs:339`), never to list membership. **It does not authenticate a
  peer** — see Context.

- **One SMTP exposure survives it.** The settings card writes through the generic setter
  (`ui/src/features/settings/EmailReportSettings.tsx:163` → `crates/kasirmu-bridge/src/settings.rs:407` →
  `Settings::set_tracked`), not the typed one, so its password is stored in plaintext, and the
  keep-on-blank merge that landed in `07eb48347` (`crates/kasirmu-core/src/export/email_report.rs:183-200`) is
  not yet on the destructive path. OPEN ITEM, being fixed separately — recorded, not implied closed.

- **It is not an authority model, and it is nowhere near exhaustive.** `RemoteSync` refuses **21** of the
  **75** declared keys, so **54 stay admissible** from a channel that authenticates nobody (Context). An
  exclusion list can only refuse what its author thought to name; that is the shape of the rule, not a
  gap in this list. The per-name breakdown, the query that re-derives it and the self-test floor live in
  [`docs/records/snapshots/2026-09-12-sync-settings-ingest-and-redirect-census.md`](../records/snapshots/2026-09-12-sync-settings-ingest-and-redirect-census.md).
  `sync_server_url` is on the admitted side, and it is the one admitted name whose reader carries a bearer
  secret, so the 54 are not equally boring.

- **Membership is a whole-name fold, so the scoped spellings the hosted API writes are admitted.
  `normalised_candidate` (`keys.rs:404`) trims and lowercases the ENTIRE name, and `credential_base`
  (`keys.rs:439`) and `is_secret_setting_key` (`keys.rs:508`) compare that fold by equality against the
  list — so `smtp_config:tenant-a`, the `{base}:{tenant}` form `crates/kasirmu-api/src/pg.rs` writes through
  `scoped_setting_key`, resolves to `None` while bare `smtp_config` resolves to a refusal. Both functions
  are deliberately SUFFIX-BLIND and say so at `keys.rs:424-436`; the choice is pinned by
  `decision_pin_credential_base_is_suffix_blind` (`keys_tests.rs:316`) and the file's shape is policed by
  `decision_pin_membership_tests_live_only_in_the_identity_functions` (`keys_tests.rs:451`). This ADR
  admits a value it would refuse unscoped; the blind spot has a recorded owner, the credential-suffix
  wave, and is not closed here.

- **The same key has a second writer that this policy does not govern.** ADR #11's migration redirect
  persists `sync_server_url` via `persist_migration_url` (`platform/sync/src/daemon_tick.rs:77-87`) →
  `Settings::set_sync_server_url` (`typed.rs:327`) → the **bare** `Self::set` (`raw.rs:37`), never
  `set_with_policy` (`raw.rs:98`). That write is untracked — no delta row, no audit row, nothing for
  `admits()` to have decided. So on this one key there are two independent ways of not checking: an
  exclusion list that omits the name, and a write path that never consults the list. Pinned by
  `8d9253c7e`.

- **The prefix half of the rule lives in `raw.rs`, where the `keys.rs` ratchet cannot see it.**
  `is_manager_owned_key` is defined at `raw.rs:781`, outside the identity functions, while the
  membership-shape test named above only polices `keys.rs`. A future allow-list that grows a prefix
  therefore shrinks the admitted set with every `keys.rs` pin still green — the drift direction nothing
  currently catches, and the reason `is_non_exportable_setting_key(key) || is_manager_owned_key(key)`
  reads as two predicates from two files rather than one rule.

**Pinned state, so this section reads as open work and not as a decision already implemented:** three
redirect hazard pins at `8d9253c7e` (`platform/sync/src/daemon_tests.rs` — status-blindness, no TLS floor,
no shape check) and one ingest hazard pin at `29f8f2634` (`platform/sync/src/queue_tests.rs` — the open
namespace). **All four are to be INVERTED, not deleted, when a guard lands.** An ADR that only describes
the guard is how next month reads this as done.

Nothing above is verified end to end; every claim traces to a named file or one of the six commits.

> last audited 11-10-26 by docs-auditor
