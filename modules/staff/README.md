<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (re-verified, no repair) · Re-derived every load-bearing claim against HEAD; see the dated section at the end. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · Supersedes the 2026-10-08 stamp (kept verbatim below with the 2026-07-22 and 2026-07-31 markers). · REPAIRED: two lines sat BELOW the machine-read audit footer (`> audit: Phase 3 Module-Level Documentation Audit` and `> status: ACCURATE (verified against actual codebase)`). A duplicate status line under the footer is exactly the stacked-stamp class the footer convention forbids, and it made the file's freshness signal ambiguous — removed, leaving one footer. · VERIFIED AND LEFT ALONE: every owned path resolves; the manifest block matches `modules/staff/manifest.json` (perms `staff:view`/`staff:edit`/`staff:auth`); the three hooks are stubs and their log strings match `modules/staff/src/lib.rs`; the transitional-boundary paragraph (staff CRUD IPC disabled/unregistered, physical migration still a separate phase) re-reads correctly. · NOT re-measured: the STAFF-01..07 security behaviours, which belong to the auth lane and are already pinned by the audit-open-findings record. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:

  [Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · Supersedes the 2026-07-22 marker below, kept verbatim. Repaired: the §Lifecycle section described the three hooks as performing work ("Validates configuration", "Prepares for staff operations", "Cleans up resources"). Verified against modules/staff/src/lib.rs: each hook is a STUB — it logs a message and returns Ok(()) — with "In future phases, this will:" comments naming what is planned (event-bus handler registration, cache warm-up). The section now says so, matching the correction modules/sales/README.md already carries. Note the sibling paragraph on the transitional boundary — that staff CRUD IPC is disabled/unregistered and physical migration into modules/staff/ is a separate phase — was re-verified and still reads correctly. · Repaired against branch 0.0.41.]

  [Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings) · all owned paths verified: crates/kasirmu-core/src/user.rs + db/staff.rs, commands/{staff,auth}.rs, features/staff, api/staff.ts, shared-ui/locales/staff.ftl; modules/staff/src/lib.rs has StaffModule; manifest deps [] + permissions [staff:view,staff:edit,staff:auth] match · Kernel API matches]

  [2026-07-31 · audit/06 remediation: commands are session-scoped (*_scoped, STAFF-01), role-hierarchy enforced (STAFF-02), PIN rotation invalidates sessions (STAFF-03), profile+workspace save has compensating rollback (STAFF-05), uniform pre-auth response (STAFF-06), device/global login rate limiter (STAFF-07); legacy staff IPC commands disabled/unregistered; see the Staff section in docs/records/audit-open-findings.md]
-->

# Staff Module

**Status:** Active (Phase 2.7)

## Overview

The Staff module owns the staff management vertical. It handles user CRUD, role management, authentication, and session handling.

## Module Info

| Field        | Value        |
|--------------|--------------|
| ID           | `staff`      |
| Version      | `1.0.0`      |
| Dependencies | `[]`         |
| Permissions  | `staff:view`, `staff:edit`, `staff:auth` |

## Currently Owns

- **Policy** — Staff policy and DTO mapping (`modules/staff/src/policy.rs`): the role-authoring grant ceiling, role-assignment policy, staff-change reach, permission gate and staff/assignment/role DTO mappers, moved from `crates/kasirmu-bridge/src/staff.rs` (2026-12-28); the bridge keeps the session-scoped doors and delegates through thin wrappers
- **Types** — User and Role domain types (defined in `platform_core::staff` / `platform_core::rbac`, re-exported by `crates/kasirmu-core/src/user.rs` — ADR-61 moved them there on 2026-09-28; that file is a re-export stub, not the definition)
- **Backend** — User/Role CRUD (`crates/kasirmu-core/src/db/staff.rs`)
- **Commands** — Staff Tauri commands (`apps/desktop-tauri/src/commands/staff.rs`, `apps/desktop-tauri/src/commands/auth.rs`)
- **Frontend** — Staff management screen (`ui/src/features/staff/`)
- **API** — TypeScript API client (`ui/src/api/staff.ts`)
- **Locale** — Fluent translation strings (`shared-ui/locales/staff.ftl`)

Apart from the policy bodies above, these files remain in their original locations while the module boundary is transitional. The production security boundary is already session-scoped: legacy staff CRUD IPC commands are disabled and unregistered. Physical migration of the remaining pieces into `modules/staff/` remains a separate architectural phase.

## Policy invariants

- **Staff DTOs render the effective role.** `to_staff_dto`/`to_staff_dto_with_role_name` render `role_id` (and resolve `role_name`) from the assignment row when one exists, falling back to `users.role_id` only for a legacy row without one — the same resolution authorization uses — so a divergent account is never displayed (or re-saved from the DTO) under the stale users spelling. A caller pre-resolving `role_name` must resolve it for that effective id. Pinned by `staff_dto_renders_the_effective_assignment_role_not_the_users_spelling`.
- **Org-global reach requires a live preset role still carrying its exemption grant.** Unrestricted staff reach (`caller_staff_reach` returning `None`) is reserved for a caller whose effective role (assignment first, `users.role_id` fallback) is the builtin Owner or Admin **and** that role row is live (`deleted_at IS NULL`). The live row must still carry the grant the exemption derives from — `*` for Owner, `staff:manage_roles` for Admin (`Role::has_permission`); a preset narrowed away from that key, or whose grants cannot be read, confers no unrestricted reach and its holder falls back to restricted assignment reach (or the absent-row refusal). Pinned by `org_global_reach_requires_the_preset_grant_not_just_the_id`. A trashed Owner/Admin role confers no org-global reach, and a caller with no readable assignment is refused with the staff-scope refusal. Restricted reach fails closed the same way: an assignment whose holder has no user row, or whose assignment role is trashed, missing, or live with unreadable stored grants (a readable empty grant set is proven empty and keeps its reach), holds no staff reach at all (pinned by `unreadable_grants_caller_role_holds_no_staff_reach`) and refuses with the same staff-scope refusal, rather than administering accounts inside the assignment for a caller whose effective role grants nothing; the check runs after the assignment verdict, so a faulted assignment table still surfaces as a Core error for an unknown caller. Pinned by `trashed_or_missing_caller_role_holds_no_staff_reach`. The assignment must also not narrow the caller: a scoped Owner/Admin assignment (branch list, or location/entity-bound) confers only that restricted reach, never org-global roster/PIN-reset/global-grant reach; an org-wide row or the legacy absent row keeps the preset's org-global reading, and an unreadable assignment is not org-global. Pinned by `scoped_preset_assignment_does_not_confer_org_global_reach`.
- **A dead holder holds nothing.** An inactive or trashed-but-active caller (`user_is_live` false) resolves to no effective role in the grant ceiling (no grants, no Owner exemption), is treated as grantless by `enforce_role_assignment_policy`, and is refused by `caller_staff_reach` outright — neither org-global nor assignment reach — regardless of the role id on the row. Holder liveness is checked in the policy itself, so a caller that forgets the core gate cannot recover the grants; an unknown caller keeps the existing verdict path.
- **A corrupt assignment proves no role.** When an assignment row exists but cannot be read, `users.role_id` is never resurrected as a fallback for grants or reach: the caller resolves to no effective role in the authoring ceiling (no grants, no Owner exemption) and is not org-global, so `caller_staff_reach` refuses with the staff-scope refusal — even when `users.role_id` spells Owner/Admin. An *absent* assignment is not corrupt: the legacy `users.role_id` fallback still applies there.
- **Last-owner protection: either spelling triggers, only effective org-global Owners count.** A target counts as Owner for the demote/deactivate guard when either `users.role_id` or their assignment row names the builtin Owner role. The census counts only active holders who actually hold org-global full access: the live Owner role must still carry `*` (a narrowed, unreadable, trashed, or missing preset means zero effective Owners), and the holder's assignment must be org-wide or the absent legacy row — a branch-scoped Owner, a phantom Owner (assignment demoted), an unreadable assignment, and an id carried by more than one live row count for nobody — duplicates mean a rebuilt/restored table, and the demote/deactivate write updates by id, both rows at once (pinned by `duplicate_owner_rows_do_not_inflate_the_last_owner_count`). The guard blocks when the target is the sole effective Owner, or when no effective Owner remains and the target is an owner-spelled recovery account; removing a non-effective owner spelling while an effective Owner remains is not frozen. Pinned by `last_owner_count_requires_an_effective_org_global_owner`. The scope door is the twin: `enforce_staff_scope_policy` refuses a requested scope that is not org-wide (`global` mode over the organization — scoped all/all and a `global` mode bound to one location are not org-wide) when the target is the sole effective Owner (`PermissionDenied` "cannot narrow the last active Owner below org-global scope"), on the org-global-caller arm too and judged last on the restricted arm so the distinct refusal is no oracle for an out-of-scope account; narrowing one of two effective Owners, a non-Owner, or an already-scoped owner-spelled account, re-saving org-wide, and leaving scope untouched stay allowed. With zero effective Owners, an org-wide owner-spelled account is the recovery path, so stripping its org-wide scope refuses too (`PermissionDenied`, same wording; either role spelling, including an absent legacy assignment row). Pinned by `scope_policy_must_not_narrow_sole_effective_owner` and `scope_policy_must_not_narrow_owner_recovery_when_no_effective_owner`. The restricted arm is pinned separately by `scope_policy_restricted_caller_must_not_narrow_sole_effective_owner`. Duplicate live Owner role rows likewise prove no effective Owner: the first-row read could surface a `*` row hiding an empty second row the count read as full access, while every grant-deciding door judges that caller ambiguous and holding nothing, so the counted Owner could not administer staff yet its count let an Admin demote or narrow the recovery account. Pinned by `duplicate_owner_role_rows_prove_no_effective_owner`.
- **Duplicate target rows are judged by every spelling.** In a rebuilt/restored `users` table without the primary key, the target-side arms judge an id by every live `users.role_id` row carrying it plus the assignment row (and the first row `get_user` surfaces, trashed included), because every write lands by id on all rows at once: a Lite first row cannot hide an Admin second row from the PIN-reset/demote grant arm, nor an Owner second row from the last-owner/recovery guards. Pinned by `duplicate_target_user_rows_are_judged_by_every_spelling`.
- **Assignment dimension lists normalize at the spec boundary.** `assignment_spec` trims `branch_ids`/`workspace_keys`, drops blank entries, and collapses duplicates in first-seen order — the same reading `scope_id` gets — so a padded id cannot store as a scope row that grants nothing while the DTO renders it as held, and a duplicate id cannot abort the staff write on the dimension tables' composite PK as a Db fault. Pinned by `assignment_spec_normalizes_dimension_id_lists`. A garbled spelling refuses the whole spec instead: a `scope_id` or retained `branch_ids`/`workspace_keys` entry carrying a control or invisible format character (U+00AD, U+200B–U+200D, U+2060, U+FEFF) after trimming is `Invalid` naming the field — never stripped into the identity it almost names, and never silently dropped to narrow the grant; lists dropped by a global/explicit-all scope are not judged. Pinned by `assignment_spec_refuses_garbled_scope_identity_spellings`.
- **Global and explicit-all assignments carry no lists.** `assignment_spec` persists `global` as all/all with both dimension lists dropped whatever the args carry, and a scoped dimension marked `all` likewise drops its list — only a list dimension keeps its normalized ids. `assignment_dto` renders the same effective scope (`dimension_flags`), so a legacy global row with stale flags/lists never renders or round-trips as list-restricted. Pinned by `global_assignment_never_renders_or_persists_as_list_restricted`. **Org-wide scope is granted only by an org-wide caller:** a scoped all/all caller covers every branch/workspace dimension yet does not hold org-wide status, so requesting `global`/`organization` (on create or on themself) refuses with the uniform staff-scope `PermissionDenied`; only a caller whose own assignment is already org-wide may grant it. Pinned by `scope_policy_scoped_all_all_caller_must_not_grant_org_wide`.
- **Full-access role assignment is Owner-only.** A role whose stored grants contain `*` may only be assigned by a caller who already holds `*`: `staff:manage_roles` lets an Admin assign roles beyond their own grants, but minting a new Owner is ownership transfer, and the authoring ceiling already refuses a non-Owner a `*` grant, so assignment must not be the way around it. Judged on the grants the role id will actually carry, trashed or not: a builtin preset row narrowed below its preset is judged by the union of its stored grants and the preset grants the seeder restores (a narrowed Owner preset is full access however empty its stored row reads), and duplicate rows under one id in a rebuilt/restored table are judged by the union over every live or trashed row — unreadable if any row is — never by the first row scanned. The same judged union decides `role_grants_subset_of_caller`, so assigning such a role, or PIN-resetting its holder, takes the same authority as handing out the widest grants it carries. Pinned by `narrowed_preset_role_is_judged_by_its_preset_grants` and `duplicate_role_rows_are_judged_by_the_widest_row`; editing an account that already effectively holds that exact role mints nothing and stays allowed, but an unreadable assignment proves no current grant and earns no exemption. Refusal: `PermissionDenied` "only an Owner may assign a role with full access". Pinned by `full_access_role_assignment_is_owner_only`. Exact keys never compose upward: holding every current `sales:*` key does not author, assign, or touch the `sales:*` wildcard (nor does `sales:*` equal `*`), and legal-entity reach inherits downward only. Pinned by `exact_keys_do_not_compose_upward_to_a_domain_wildcard` and `scope_policy_legal_entity_reach_inherits_downward_only`.
- **Unreadable role grants are unprovable, not empty.** A role whose stored `permissions` cannot be parsed as a string array grants nothing today (`permission_keys` collapses malformed JSON to the empty set for rendering and authorization), but grant-deciding policy never reads it as the empty set: it is not a subset of any caller (`role_grants_subset_of_caller` is false, so assigning it — or resetting its holder's PIN — takes the `staff:manage_roles` arm), and because a malformed array can hide a literal `*`, `staff:manage_roles` alone does not suffice to hand it out: only a caller who already holds `*` may assign it, refused otherwise as `PermissionDenied` "only an Owner may assign a role whose grants cannot be read". Editing its existing holder in place, or demoting that holder to a readable role, mints no new grant and stays allowed for a `staff:manage_roles` caller — that is the recovery path while the stored grants are repaired, after which the role revives whole. Pinned by `unreadable_role_grants_are_not_a_subset_nor_assignable_by_a_non_owner`.
- **The Owner authoring exemption requires the full-access grant.** The role-authoring ceiling (`enforce_role_authoring_grants`, behind create/update/delete/restore role) exempts only a caller whose effective role is the builtin Owner **and** whose stored grants still carry `*`. A stored Owner row with unreadable or narrowed grants is judged by what it holds like every other caller — authoring beyond its grants, including `*` itself, refuses `PermissionDenied`; Admin is never exempt. Pinned by `authoring_ceiling_owner_exemption_requires_the_full_access_grant`.
- **The repository facade reads live rows only.** `StaffRepository::get_user`/`get_role` (and the `StaffService` facade over them) filter `deleted_at IS NULL`: a trashed account — whose projection carries `pin_hash` — or a trashed role reads as absent, never as an ordinary live row. The core raw twins stay unfiltered for the policy and trash doors that must see trashed rows; this facade has no trash surface. Pinned by `get_user_and_role_do_not_return_trashed_rows`. The id match pins `COLLATE BINARY`, so a rebuilt/restored table declaring `COLLATE NOCASE`/`RTRIM` cannot resolve a case-variant or padded spelling — `pin_hash` and role grants included — and more than one live row carrying the id refuses `Validation` on `id` as an ambiguous identity (at most two rows read) instead of first-row-wins. Pinned by `exact_match_ignores_column_collation` and `get_user_and_role_refuse_duplicate_id_rows`.
- **Self-role changes are judged against the effective role.** Naming the stale `users.role_id` spelling of a divergent account is a role change and refuses (`you cannot change your own role`); re-saving the effective role is the idempotent replay and stays allowed.

An ambiguous caller identity holds no grants and no reach: duplicate user rows, multiple stored role spellings for the caller, or duplicate live rows under the caller's role id make grant-subset and effective-role reads answer as no role, `caller_staff_reach` refuse scope, and the role-assignment door refuse outright (`PermissionDenied`, "caller identity is ambiguous") rather than judging the caller by whichever row a scan surfaces first. Pinned by `duplicate_caller_rows_hold_no_grants_or_reach`. Duplicate assignment rows are judged by every readable spelling (first-row vs map-last disagreement, or a readable row beside a corrupt one): an ambiguous caller holds no grants/reach, an ambiguous target is covered by nobody restricted and counts as Owner-spelled/org-wide where any spelling says so, and duplicate-assignment holders never inflate the effective-Owner count; identical duplicate rows are indistinguishable and carry no second spelling. Pinned by `duplicate_assignment_rows_are_judged_by_every_spelling`.

## Lifecycle

The module implements `foundation::contracts::Module`. **Its lifecycle hooks are currently stubs** — each logs a message and returns `Ok(())`; none touches the database or event bus yet (`modules/staff/src/lib.rs`):

1. **`on_load`** — logs "validating configuration" (a future phase will register event handlers with the event bus, e.g. `staff.created`)
2. **`on_start`** — logs "ready to manage staff" (a future phase will warm any in-memory caches for staff lookup)
3. **`on_stop`** — logs "cleaning up"

## Registration

Registered with the kernel during application setup:

```rust
use modules_staff::StaffModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(StaffModule::new()))?;
kernel.load_all()?;
kernel.start_all()?;
```

## Manifest

```json
{
  "id": "staff",
  "name": "Staff",
  "version": "1.0.0",
  "dependencies": [],
  "permissions": ["staff:view", "staff:edit", "staff:auth"]
}
```

## Re-verified 2026-12-09

Nothing on this page had drifted, including its most consequential claim.

- The types are still re-exported rather than defined here: `crates/kasirmu-core/src/user.rs`
  is a stub carrying `pub use platform_core::staff::{Role, User, UserId, seed_users};`.
- The security boundary claim still holds: of the 510 commands registered in
  `apps/desktop-tauri/src/lib.rs`, every staff CRUD command is the session-scoped spelling
  (`list_staff_scoped`, `create_staff_scoped`, `delete_staff_scoped`, `restore_staff_scoped`),
  and no legacy unscoped variant is registered.
- `modules/staff/manifest.json` still declares `dependencies: []` and the three permissions
  listed, and `StaffModule` is registered in `platform/startup/src/lib.rs`.
- The lifecycle hooks are still stubs with the quoted log strings.

NOT re-measured: role-authoring permissions end to end — that is `docs/guides/user/` territory
and was re-derived separately.

> last audited 09-12-26 by docs-auditor
