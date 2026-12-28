-- 20261228_topology_read_grant.sql
--
-- Gate-debt slice B, 2026-12-28: the topology read doors
-- (load_topology, load_topology_template, list_topology_templates)
-- gate on the new `topology:read` key (or `topology:write`, view
-- follows manage) instead of answering any session, and the unnamed
-- legacy graph no longer answers branch-scoped callers. The Manager,
-- Admin and Auditor presets grant `topology:read` (Manager opens the
-- Topology screen view-only; Auditor already reads revision history
-- through `audit:view`).
--
-- WHY A MIGRATION AT ALL. The preset change in
-- `platform/core/src/rbac_presets.rs` reaches only fresh installs and
-- explicit reseeds: nothing reseeds roles on startup, provisioning
-- replay early-returns before its seed step, and the authoritative
-- global identity DB of an existing install is never reseeded. Without
-- these statements an existing merchant's Manager/Admin/Auditor rows
-- would keep refusing every topology read the ruling meant to allow.
-- The migration runner applies on shell boot and on every store-DB
-- open, so the grant reaches the global DB and every store DB.
--
-- SCOPE. The exact-id predicates touch only the built-in
-- `role-manager`, `role-admin` and `role-auditor` rows. Authored
-- custom roles (ids outside the preset table) are untouched, as are
-- the Staff and Custom presets. A hand-edited grant list keeps every
-- grant it already has; this appends one key.
--
-- Idempotent by construction: the NOT LIKE guard means a re-run, a
-- drifted re-apply, or an install already reseeded from the new
-- preset changes nothing and never double-grants. The empty-array
-- case is spelled out so no leading comma is produced; a permissions
-- value that is not a JSON array shape is left alone rather than
-- rewritten.
UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["topology:read"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"topology:read"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"topology:read"%';
UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["topology:read"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"topology:read"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"topology:read"%';
UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["topology:read"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"topology:read"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-auditor'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"topology:read"%';
