-- 20261214_primary_location_placeholder_repair.sql
-- Repair installs provisioned while the desktop shell's placeholder was primary.
--
-- THE DEFECT. `apps/desktop-tauri/src/state.rs` `seed_primary_store` writes a
-- placeholder primary location ('default' / 'Main Store') BEFORE the first-run
-- wizard, so a pre-provision boot has a store to open. `provision_device` then
-- asked only "does SOME primary row exist?" and, finding the placeholder, wrote
-- the merchant's own location with `is_primary = 0`.
--
-- WHY IT MATTERED. After provisioning the `terminals` table is empty, so
-- `resolve_boot_store` has no device binding and falls back to the primary row —
-- which was the placeholder, a row that owns no `workspace_instances`. The
-- workspace list for that id came back empty, so the UI never found an admin
-- instance and never called `create_session`: no session token existed for the
-- life of the app. Every session-scoped screen then degraded silently instead of
-- erroring — Staff Management → Roles kept its loading skeleton and Save was a
-- no-op, which the operator reported as "add role is not working".
--
-- WHAT THIS DOES. Two statements, ordered so the partial UNIQUE
-- (`idx_locations_primary`, on `is_primary = 1`) is never violated mid-way:
--
--   1. Demote the placeholder — only when it is the primary, only when it still
--      carries one of the two SHIPPED names, and only when some other location
--      exists. A merchant who renamed the placeholder has claimed it; a fresh
--      install has no other location and keeps its only store.
--   2. Promote ONE other location — chosen by workspace-instance count first, so
--      the row the boot fallback lands on is the one that actually has
--      workspaces. Ties break oldest-first, then by id, so the choice is stable.
--
-- Guarded by `NOT EXISTS (… is_primary = 1)`, so this is a no-op on every install
-- that already has a merchant location as primary — including a second terminal
-- of the same merchant. Re-running it is a no-op too (forward-only contract).
--
-- The code fix in `provisioning.rs` stops NEW installs reaching this state; this
-- repairs the ones that already did.

UPDATE locations
   SET is_primary = 0
 WHERE is_primary = 1
   AND id = 'default'
   AND name IN ('Main Store', 'Default Store')
   AND EXISTS (SELECT 1 FROM locations WHERE id <> 'default');

UPDATE locations
   SET is_primary = 1
 WHERE id = (
       SELECT l.id
         FROM locations l
        WHERE l.id <> 'default'
        ORDER BY (SELECT COUNT(*) FROM workspace_instances wi WHERE wi.location_id = l.id) DESC,
                 l.created_at ASC,
                 l.id ASC
        LIMIT 1
   )
   AND NOT EXISTS (SELECT 1 FROM locations WHERE is_primary = 1);
