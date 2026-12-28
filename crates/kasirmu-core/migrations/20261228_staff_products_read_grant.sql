-- 20261228_staff_products_read_grant.sql
--
-- Owner ruling, 2026-12-28: the Staff preset grants `products:read` so a
-- cashier can resolve barcode/SKU lookups at the register (the lookup
-- doors gate on that key; the DTO carries cost, supplier and notes, and
-- that visibility is the accepted cost of the grant, chosen over a
-- cost-free POS lookup DTO).
--
-- WHY A MIGRATION AT ALL. The preset change in
-- `platform/core/src/rbac_presets.rs` reaches only fresh installs and
-- explicit reseeds: nothing reseeds roles on startup, provisioning
-- replay early-returns before its seed step, and the authoritative
-- global identity DB of an existing install is never reseeded. Without
-- this statement an existing merchant's Staff row would keep refusing
-- every register lookup the ruling meant to allow. The migration
-- runner applies on shell boot and on every store-DB open, so the
-- grant reaches the global DB and every store DB.
--
-- SCOPE. The exact-id predicate touches only the built-in `role-staff`
-- row. Authored custom roles (ids outside the preset table) are
-- untouched, as are the other presets. A hand-edited Staff grant list
-- keeps every grant it already has; this appends one key.
--
-- Idempotent by construction: the NOT LIKE guard means a re-run, a
-- drifted re-apply, or an install already reseeded from the new preset
-- changes nothing and never double-grants. The empty-array case is
-- spelled out so no leading comma is produced; a permissions value
-- that is not a JSON array shape is left alone rather than rewritten.
UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["products:read"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"products:read"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"products:read"%';
