---
num: 71
area: core
title: "ADR-71: The merchant's location is the install's primary, and the shell's placeholder defers to it"
status: ACCEPTED — provisioning demotes the untouched install placeholder and promotes the location it creates
---

# ADR-71: The merchant's location is the install's primary, and the shell's placeholder defers to it

**Status:** ACCEPTED — provisioning demotes the untouched install placeholder and promotes the location it creates
**Date:** 2026-12-14
**Recorded against:** branch `0.0.42`
**Tags:** provisioning, locations, workspaces, session, staff, desktop-tauri, first-run

---

## 1. Context

### 1.1 Two writers created a "primary" location, and only one was the merchant's

The desktop shell seeds a placeholder before the first-run wizard:

```rust
// apps/desktop-tauri/src/state.rs — seed_primary_store, called after migrations
INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, ...)
VALUES ('default', 'Main Store', '', '', 'USD', 'UTC', 1, ...)
```

It exists so a boot before provisioning has a store to open. The bridge test harness
writes the same shape with a different name (`kasirmu_core::migrations::seed_provisioned_baseline`:
id `'default'`, name `'Default Store'`).

`provision_device` then created the merchant's real location and asked one question
about it:

```rust
let has_primary: bool = tx.query_row(
    "SELECT EXISTS(SELECT 1 FROM locations WHERE is_primary = 1)", [], |r| r.get(0))?;
... VALUES (..., i32::from(!has_primary), ...)
```

On a desktop first run the placeholder already answered yes, so the merchant's
location was written **`is_primary = 0`** — permanently, because nothing later
promoted it.

### 1.2 The consequence was a silent total loss of the session, not a wrong flag

`terminals` is empty after provisioning, so `resolve_boot_store`
(`crates/kasirmu-bridge/src/workspaces.rs`) has no device binding and falls back to
`get_primary_location()` — the placeholder. Every `workspace_instances` row points at
the merchant's location, so:

1. `list_workspaces` for the resolved id returned **zero rows**;
2. `ui/src/contexts/WorkspaceContext.tsx` found no `admin` instance, so `tokenInstance`
   was null and `create_session` was **never called**;
3. `sessionToken` stayed null for the life of the app.

Nothing in that chain raised an error, because each step treated the absence as a
legitimate empty state. The user-visible result was every session-scoped screen
degrading quietly: Staff Management → Roles rendered its loading skeleton forever and
Save was a no-op — reported as **"add role is not working"** — with no message on
screen and no line in the log.

### 1.3 Why no test caught it

Every fixture seeded the location and its workspaces together. `temp_conn()` is
`fresh_db()` + `seed_provisioned_baseline`, which writes `'default'` **with** the five
`default-*` instances attached — the one consistent state production never reached.
`provisioning_tests.rs` even documented the assumption: "the baseline migration still
seeds a 'Default Store' row". The harness reproduced consistency; the bug lived in the
gap between the shell's placeholder and the merchant's location.

One existing test asserted the defect as a requirement:
`setup_tests.rs` had `assert_eq!(is_primary, 0)` with the note "is_primary is 0 when a
primary location already exists in the baseline DB".

## 2. Decision

**The location `provision_device` creates is the install's primary whenever the only
competing primary is the untouched install placeholder.**

- `crates/kasirmu-core/src/db/provisioning.rs` reads the existing primary's **id and
  name**. If it is the placeholder — `id == 'default'` **and** name is one of the two
  shipped values (`'Main Store'`, `'Default Store'`) — it is demoted to
  `is_primary = 0` inside the same transaction, then the merchant's location is
  inserted with `is_primary = 1`.
- The demote happens **before** the insert. The partial UNIQUE
  `idx_locations_primary` (on `is_primary = 1`) makes the reverse order a constraint
  violation, not merely untidy.
- **Any other primary is left alone** and the new location stays secondary. Two
  terminals of one merchant share a primary by design; promoting the second would
  either fail that index or silently move the install's boot target.
- The name is checked as well as the id: a merchant who renamed the placeholder has
  claimed it, and demoting it would discard a location they meant to keep.
- `crates/kasirmu-core/migrations/20261214_primary_location_placeholder_repair.sql`
  repairs the installs that already reached the broken state: demote the placeholder
  (only when it is primary, still carries a shipped name, and another location
  exists), then promote exactly one other location **ordered by workspace-instance
  count**, so the row boot lands on is the one that owns the workspaces. Both
  statements are guarded, so it is a no-op on a healthy install and idempotent.

The UI half is the same decision seen from the other end: **a missing session token
must be stated, never rendered as an empty success.** `RoleAuthoringPanel` and
`StaffManagementScreen` previously returned on a null token before their `finally`
could clear `loading`, so the panel showed a skeleton forever and Save did nothing.
Both now surface `sessionError` (or `workspace-session-token-error`) as an alert.

**Superseding note (2026-12-28):** at startup, if locations exist but none is primary, exactly one is promoted: a merchant location over the untouched install placeholder, then the canonical `default`, then the location owning the most workspaces (oldest first). An existing primary is never displaced. The default-tenant subscription reconcile does not copy the legacy cleartext API key; the live key remains sealed in settings only.

## 3. Consequences

- **The reported symptom is gone and unrepeatable on a new install.** A provisioned
  desktop resolves boot to the merchant's location, finds its admin workspace, mints a
  session, and role authoring works.
- **Installs already provisioned are repaired by a migration, not by a support step.**
  No data is moved, no FK is rewritten, no row is deleted: only `is_primary` moves
  between two rows that already exist.
- **The one-primary invariant is preserved exactly.** The schema allows at most one
  primary row; this moves which row it is, and the tests assert the SET
  (`SELECT id FROM locations WHERE is_primary = 1`) rather than "one exists", so a
  regression to zero cannot pass.
- **The placeholder's reason for existing survives.** A pre-provision boot still has a
  store to open; it simply stops being the install's primary once the merchant has
  described their own.
- **A stale assumption in an existing test was corrected, not preserved.** The
  `assert_eq!(is_primary, 0)` in the pilot-merchant simulation now asserts 1: it had
  pinned the defect.
- **Silent degradation is the residual risk, and it is now partly addressed.** Three
  screens learned to say "no session"; other session-scoped screens still no-op on a
  null token. This ADR fixes the cause for new and repaired installs; it does not audit
  every consumer.

## 4. Alternatives considered

| Option | Why not |
|---|---|
| A — drop `seed_primary_store` and require provisioning before boot | Removes the placeholder but cannot repair installs already provisioned, and a pre-wizard boot then has no store at all. |
| B — make `resolve_boot_store` prefer a location that HAS instances | Treats the symptom and leaves the data ambiguous: two rows' worth of "which is real" would then be decided by a heuristic at every boot, and an install with a legitimately empty second location would resolve wrongly. |
| C — migrate the `'default'` row away entirely | The row has live FK dependents in general (`sales`, `products`, `customers` reference `locations`); deleting it is a data-loss risk for one flag's worth of confusion. |
| D — demote the placeholder and promote the provisioned location | Chosen. Repairs existing installs and stops new ones, keeps one primary, moves no data. |
| E — provision with `is_primary = 1` unconditionally | Violates the partial UNIQUE on any second terminal, turning a silent defect into a hard failure on a supported flow. |
