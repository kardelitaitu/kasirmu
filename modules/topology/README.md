# Topology Module

**Status:** Active (owns the topology database layer)

## Overview

The Topology module owns the node-topology persistence layer: the
branch-scoped diagram envelope, compiled runtime plan, diagram
templates, request ledger and cross-database Apply recovery journal in
the settings namespace, the immutable `topology_revisions` history
(ADR #46), semantic-validation error mapping, the Apply fingerprint,
workspace compensation on a failed Apply, and the terminal
replication client (ADR-66).

The session/permission doors, entitlement and quota gate order, and
the IPC wire shapes stay in `kasirmu-bridge`
(`kasirmu_bridge::topology::commands`); its wrappers rebuild the exact
`BridgeError` arms from this crate's `TopologyError`. Nothing in this
crate resolves a session or checks a permission — callers gate first.

## Identity contract

Present node, wire, endpoint, and branch-profile identities must be non-empty without whitespace or control characters. Malformed or non-string spellings refuse as `invalid-identity` before duplicate, endpoint, or semantic checks. Missing legacy ids retain prior behaviour, and an empty branch profile retains `branch-location-missing-identity`. The branch id `apply-recovery` is reserved: its derived diagram key is the Apply recovery journal's settings key, so the module's `topology_setting_key` and the direct-key save/restore doors refuse it `TopologyError::Invalid` ("topology branch id is reserved for the Apply recovery journal", compared on the derived key) rather than letting diagram and journal overwrite each other; foundation callers bypassing the module are not gated. Pinned by `reserved_recovery_segment_cannot_name_a_branch_diagram`.

Branch identity is exact in every revision door: `branch_id`/`tenant_id`/`org_id` predicates pin `COLLATE BINARY`, so a rebuilt/restored table declaring `COLLATE NOCASE`/`RTRIM` cannot list, restore, pin, retention-rank, or watermark another branch's history under a case-variant or padded spelling; and two rows for one `(branch, revision)` — possible only without the UNIQUE constraint — refuse as an ambiguous identity at the load, duplicate-content, and pin/unpin doors instead of first-row-wins (the pin door refuses before any write, mutating neither row). Pinned by `pinning_duplicate_revision_rows_refuses_and_mutates_neither`. Pinned by `revision_doors_match_branch_identity_exactly_not_by_column_collation`, `watermark_matches_branch_identity_exactly_not_by_column_collation`, and `duplicate_revision_rows_refuse_instead_of_first_row_wins`. Replication containment precedes idempotence: a revision outside the tenant/org/branch boundary is refused whole even when stale, never skipped as a duplicate. The revision floor precedes idempotence too: a `revision` below 1 refuses whole as `InvalidTopology` ("revision must be at least 1") at both the verify and apply doors, before the duplicate shortcut and any watermark read — 0 is the nothing-applied sentinel, not a mintable revision, and no watermark advances. Pinned by `revision_below_one_refuses_at_apply_and_verify_doors`. A `tenant_id`/`org_id`/`branch_id` containing `:` also refuses whole as `InvalidTopology`, even when it matches the configured boundary and even on a stale replay: the signed canonical payload is colon-joined with no escaping, so delimiter-bearing scopes are ambiguous (`a:b`/`c` vs `a`/`b:c` share one payload) until the format is versioned on both signing sides. The publish door refuses the same fields (400 `invalid_topology`, checked before the kill switch; the message names the field, never the value).

Signed replication envelopes are shape-checked whole after signature verification (`verify_remote_topology_revision`): a non-object payload, missing or non-array `nodes`/`wires`, or a present-but-unsupported `schema_version` refuses as `InvalidTopology` — never applied as an empty topology, and the watermark does not advance. A missing `schema_version` remains accepted as the legacy shape. The unsigned outer `contract_schema_version` is gated separately: it must lie in `1..=TOPOLOGY_CONTRACT_SCHEMA_VERSION` (currently 2) or the revision refuses whole as `InvalidTopology` with the watermark unadvanced — a future contract may carry semantics this terminal never promised to check, and a non-positive version is one no producer mints; older in-range versions still apply so an upgraded terminal can catch up. Pinned by `replicated_revision_with_unknown_contract_version_refuses_whole`. The envelope's inner `revision` must also equal the outer revision row's — a missing, non-integer, or mismatched inner revision refuses as `InvalidTopology` after signature verification and the watermark does not advance, since the live setting reads the inner number while the watermark reads the outer. A replay at an already-applied revision must also agree with what was applied: divergent `base_revision`, diagram content (compared semantically, so re-serialised identical content still skips), same-`key_id` signature, or persisted unsigned attribution (`actor`/`published_by`/`change_note`/workspace counts) refuses as `InvalidTopology` ("already applied with different content") instead of skipping as a duplicate; key rotation, an absent diagram or stored row, and an empty stored `actor` still skip. Attribution comparison is divergence detection, not authentication — first-apply attribution remains unsigned, but on the next-revision apply door the unsigned persisted fields must be producer-canonical or the revision refuses whole as `InvalidTopology` (the reason names the field, never the value): workspace counts non-negative, `change_note` already in its canonical form (trimmed, ≤500 characters, and empty when invisible-only — the publish door stores a format/bidi-only note as the empty note it renders as, so that spelling arriving here refuses whole rather than poisoning the immutable history and diverging the legitimate empty-note replay; a visible note keeps its spelling; pinned by `an_absent_or_blank_change_note_normalises_to_empty` and `first_apply_refuses_poisoned_unsigned_fields_and_legitimate_revision_still_applies`), and `actor`/`published_by` non-empty, unpadded, and control-free. A canonical-but-forged attribution can still poison a first apply; only forms the producer could never have minted are refused. Unsigned attribution (`actor`, `published_by`) must name somebody visible: an invisible-only spelling — format characters and/or bidi marks/controls rendering as blank provenance — refuses whole like a blank one, so it can never enter the immutable history or make the legitimate replay diverge. The signature must carry the producer-canonical lowercase hex spelling: an uppercase spelling of the same HMAC bytes refuses as `InvalidSignature` at verify rather than poisoning the immutable row; a row stored uppercase before this gate still matches its legitimate lowercase replay in the deflated-duplicate proof (hex case is spelling, not content). Pinned by `uppercase_signature_hex_refuses_first_apply_and_never_false_conflicts_a_deflated_row`.

A newly applied replicated revision writes three things in one SQLite transaction (`apply_single_replicated_revision`): the branch diagram setting, its compiled runtime plan (branch-scoped, compiled from the verified envelope's nodes and wires — the artifact the KDS and stock-routing consumers read), and the immutable `topology_revisions` row — honouring a remote pin in the same transaction: a revision pinned on the server lands `pinned = 1` locally, so the retention sweep can never deflate the known-good snapshot on this terminal (ADR #46 section 4), while an unpinned replicated revision still lands unpinned. The flag is unsigned outer metadata, honoured only in the preserve direction: on first apply a pinned revision lands pinned, and a pin set on the server after this terminal first applied the revision is honoured when it arrives on a duplicate replay — the replay still skips as a duplicate, but sets `pinned = 1` on the stored row so the retention sweep cannot deflate a revision the server marked known-good. An unpinned replay never clears a pin already stored, local or remote, and a remote unpin never unpins locally. Pinned by `remotely_pinned_revision_survives_local_retention_sweep` and `pinned_duplicate_replay_sets_pin_and_unpinned_replay_never_clears_it`. The retention budget saturates rather than wraps: a `keep_restorable` above `i64::MAX` keeps every unpinned snapshot instead of wrapping the SQLite OFFSET negative (treated as 0), which would have deflated them all. Pinned by `a_keep_budget_beyond_i64_keeps_everything_instead_of_deflating_all`. A pulled batch is applied in revision order, never arrival order (`run_topology_replication` stable-sorts by revision): the transport promises revisions past the watermark, not delivery order, and a permuted-but-complete batch must not gap-refuse whole on every retry and stall the terminal on a stale topology. Same-revision items keep arrival order, and a genuinely missing revision still gaps at the missing number. Pinned by `permuted_pull_batch_applies_in_revision_order_and_true_gap_still_refuses`. The watermark read and the write it authorises are one decision under the write lock: apply takes `BEGIN IMMEDIATE` before reading the watermark (containment, revision-floor, and exact-`key_id` checks still precede it), so two concurrent applies of the same revision serialise — the loser waits out the busy timeout, then skips as an idempotent duplicate (honouring a pin, committed with the skip) or refuses divergent content, never faulting the cycle with a raw UNIQUE-constraint error; verification runs inside the same transaction. Pinned by `concurrent_duplicate_apply_skips_instead_of_unique_constraint_error`. Any failure before commit rolls all three back, so the diagram can never claim a revision whose runtime plan still routes by the previous topology. The retention sweep refuses a branch carrying duplicate `(branch, revision)` rows the same way: that branch deflates nothing (ranking twins could consume the keep budget and deflate the newest revision itself), remaining branches still sweep, and the refusal surfaces as an error afterwards instead of a deflated count reading as retention done. Pinned by `sweep_refuses_branch_with_duplicate_revision_rows_and_deflates_none_of_it`.

Revision numbers never wrap. The envelope counter is `u64`, but the `topology_revisions` row, the replication watermark, `base_revision`, and the restore lookup are all `i64`, so the save door refuses whole — `TopologyError::Invalid`, "topology revision counter is at the i64 ceiling ({current}); refusing to mint {revision}" — rather than minting past `i64::MAX` (the last mintable revision is exactly `i64::MAX`); the refusal happens before any write in the transaction, so the live envelope and history stay exactly as found. The revision insert door (`insert_topology_revision_scoped`) refuses a revision above `i64::MAX` the same way, so a direct caller or a replicated revision cannot land a wrapped negative row that sorts oldest, escapes the watermark, and is deflated first by the retention sweep. Pinned by `a_revision_counter_at_the_i64_ceiling_refuses_instead_of_wrapping_negative`. The cloud publish door refuses the same mint: at `i64::MAX` it answers 409 `topology_revision_ceiling` (carrying `current_revision`) before writing anything, rather than wrapping the new revision negative where it would sort oldest and escape every terminal watermark. A stored envelope whose `revision` is present but not a u64 (string, negative, fractional, null, beyond `u64::MAX`), or that is not a JSON object at all, is corrupt and refuses `TopologyError::Internal` from `current_topology_revision` — never a silent reset to 0; only an absent setting/field reads 0 (the legacy envelope). Pinned by `current_revision_present_but_not_u64_is_corrupt_not_zero`.

## Apply compensation

Compensation deletes a created workspace row only while it still matches the creation payload under Apply-insert normalisation (type, store, trimmed name, description with absent stored empty, colour, purpose with absent stored `general`, status `active`, `bound_location_id` still NULL). Snapshot restore rewrites only the fields Apply CRUD can write — `name` and `purpose_key` on update, `status` on archive (plus `updated_at`) — so a `description`/`colour` edit made after the snapshot, e.g. between a crash and recovery replay, is never clobbered. The recovery journal is persisted before workspace CRUD, so replayed compensation for a creation that merely collided with a pre-existing workspace must not delete that workspace; a mismatched row is left intact. Residuals: a pre-existing row identical in every compared field (including NULL `bound_location_id`) is still deleted, a created row mutated after Apply is left as an orphan, and restore still overwrites post-snapshot edits to `name`/`purpose_key`/`status` — closing these needs a journal-recorded creation receipt. Profile identity in semantic-ownership validation and the workspace snapshot/compensation predicates likewise pin `COLLATE BINARY`, so a rebuilt/restored `COLLATE NOCASE`/`RTRIM` table cannot vouch for a case-variant profile or delete/rewrite a workspace the journal never named. Pinned by `semantic_ownership_profile_identity_is_exact_under_loose_collation` and `compensate_workspace_identity_is_exact_under_loose_collation`.

Setting restore (`restore_topology_setting`) restores the compiled runtime plan in the same transaction as the diagram, so KDS/stock-routing consumers never route by the compensated-away topology: a previous envelope carrying `nodes`/`wires` arrays recompiles its plan exactly as save compiled it, while a legacy/corrupt previous (restored verbatim) and the no-previous case remove the plan — an absent plan is the consumers' legacy fallback, never a wrong route. Pinned by `restore_topology_setting_keeps_the_runtime_plan_paired_with_the_diagram`.

## Warehouse stock metadata

Present numeric warehouse metadata (`stock`, `capacity`, `lowStockThreshold`) must be finite and non-negative on **every tier**: a negative or non-finite value refuses Apply with `warehouse-invalid-capacity-metadata` (node id attached) before any tier check, so a direct IPC caller cannot fabricate routing room with negative stock or disable the low-stock warning with a negative threshold. Absent or non-numeric fields stay outside this gate, zero is a legitimate value, and non-warehouse metadata is not judged. The capacity/routing arms themselves (`warehouse-at-capacity`, `warehouse-missing-stock-routing`) still run only on Pro/Premium/Enterprise.

## Read permission

`topology:read` (2026-12-28) gates the bridge read doors (`load_topology`,
`load_topology_template`, `list_topology_templates`) as
`topology:read|topology:write` within the caller's branch assignment;
branch-scoped callers are refused the unnamed legacy graph. The
Manager/Admin/Auditor presets grant it, and existing installs receive it
from migration `20261228_topology_read_grant.sql` (built-in role rows only,
custom roles untouched). Revision history stays `audit:view` plus branch
scope.

## Module Info

| Field        | Value              |
|--------------|--------------------|
| ID           | `topology`         |
| Crate        | `modules-topology` |
| Version      | `1.0.0`            |
| Dependencies | `["settings"]`     |
| Permissions  | `topology:read`, `topology:write` |

The `settings` dependency is the settings namespace the envelope,
templates, runtime plan, ledger and recovery journal live in, reached
through the `kasirmu_core::Settings` facade plus one prefix-scoped
template key listing (grant-marked in `src/persistence.rs`).

`TrustedKeyRegistry` Debug output is redacted: key ids print (sorted, for rotation diagnosis) with every value as `<redacted>`, including through `TopologyReplicationConfig`, so HMAC key material never reaches a log line. Pinned by `trusted_key_registry_debug_never_prints_key_material`. Empty registered key material verifies as untrusted (`verify_remote_topology_revision` refuses it as `UntrustedKeyId`, rotation-to-empty included), pinned by `empty_trusted_key_material_never_verifies`. A present-but-inexact `key_id` likewise refuses as `MissingKeyId` at the verify door and in apply before the duplicate shortcut — empty, whitespace- or invisible-only, padded, or control-bearing spellings are not identities (`""` is the absent sentinel every revision-row reader maps to `None`), so a registry secret stored under such a spelling cannot authenticate a revision or be stored as its provenance, and a divergent replay citing the padded twin of the stored key cannot skip as an idempotent duplicate; the value is never echoed, and an absent `key_id` keeps its existing meaning. Pinned by `empty_key_id_refuses_at_apply_and_verify_doors` and `inexact_key_id_refuses_at_verify_apply_and_duplicate_doors`.

## Layout

- `src/persistence.rs` — envelope/template save-load, recovery journal,
  workspace snapshot/compensation, ownership and capacity gates.
- `src/revisions.rs` — `topology_revisions` reads/writes, signing,
  pinning, retention cleanup, Apply audit.
- `src/replication.rs` — terminal replication client: transport
  abstraction, signature verification, watermark tracking, atomic
  apply of web-authored revisions.
- `src/semantics.rs` — semantic-validation mapping, Apply fingerprint,
  ledger/envelope helpers, current-revision read.
- `src/model.rs` — `CreateInstanceRequest`, the Apply creation shape
  hashed into the fingerprint and persisted in the recovery journal.
- `src/error.rs` — `TopologyError`, arm-for-arm the former bridge
  failure shapes.

## Registration

Registered with the kernel during application setup in
`platform/startup/src/lib.rs::init_module_system`. The lifecycle hooks
only log; the domain bodies are called directly by the bridge doors.
