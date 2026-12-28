-- 20261228_staff_preset_revocation_repair.sql
--
-- Staff preset revocation repair, 2026-12-28. Commit 97e7abde3
-- (2026-08-16) narrowed the Staff preset in
-- `platform/core/src/rbac_presets.rs` from a broad grant list to the
-- current checkout-only set, removing the 41 grants named below, but
-- shipped no roles migration. The preset table reaches only fresh
-- installs and explicit reseeds: nothing reseeds roles on startup,
-- provisioning replay early-returns before its seed step, and the
-- authoritative global identity DB of an existing install is never
-- reseeded. An install seeded before 2026-08-16 therefore still
-- holds all 41 removed grants on its `role-staff` row -- including
-- `staff:read_identity`, `staff:read_payroll` and `sales:void` --
-- however current its binary is. This is the revocation counterpart
-- of the grant repairs shipped earlier today
-- (20261228_staff_products_read_grant.sql and
-- 20261228_preset_grant_repair.sql, whose headers left past
-- revocations as a separate decision); this file is that decision
-- for the one preset that ever lost grants. No other preset ever
-- lost a grant, and the retired cashier/kitchen rows were already
-- deleted by an earlier migration, so both are out of scope.
--
-- SCOPE. The exact-id predicate touches only the built-in
-- `role-staff` row, and only the 41 keys below are removed. Every
-- other grant on the row survives in its original order, duplicates
-- included -- in particular `products:read` and the temporary
-- `sales:override_price` bundle grant are current preset grants and
-- are NOT revoked here. Authored custom roles holding the same keys
-- and the other presets (Manager/Admin legitimately hold several of
-- these keys) are untouched. A Staff row that does not exist is not
-- created here.
--
-- SEEDER-OWNED ROW. Preset rows are seeder-owned: the role editor
-- refuses preset ids, and any explicit reseed overwrites the row
-- from the preset table wholesale. A removed grant still present on
-- the row therefore cannot be a recorded merchant decision, and
-- revoking it is consistent with the established ownership model.
-- The accepted tradeoff, stated plainly: a grant from the list
-- below that was re-added to the Staff row by hand-editing the
-- database is removed once, on the next shell boot or store-DB
-- open. Authored custom roles are the supported way to keep such a
-- grant, and they are untouched.
--
-- ORDERING. Registered at the registry tail, after
-- 20261228_preset_grant_repair.sql, and that order is load-bearing:
-- on a drift re-apply the registry replays in order, so grant
-- appends land first and this revocation has the last word on the
-- Staff row, converging it on the current preset. Both repair
-- files are frozen after this change: editing either one later
-- changes its checksum and re-applies it out of the sequence it was
-- written for, so a future preset change ships a new migration at
-- the tail instead of amending these.
--
-- Idempotent by construction: the EXISTS guard means a re-run, a
-- drifted re-apply, or an install already reseeded from the current
-- preset changes nothing -- a true no-op, `updated_at` included.
-- A permissions value that is not a JSON array of strings (not
-- JSON, malformed, a JSON scalar/object, or an array holding
-- non-text elements) is left byte-identical rather than rewritten
-- or erroring; a row holding only stale grants repairs to `[]`.
-- Data-only: no table, index or trigger, so the schema surface
-- pins are unchanged and the PG twin needs no edit (the generator
-- drops DML; a fresh PG schema seeds roles from presets, so it
-- never holds the stale grants).

UPDATE roles
SET permissions = (
        SELECT json_group_array(value ORDER BY key)
        FROM json_each(roles.permissions)
        WHERE value NOT IN (
            'audit:export', 'audit:view', 'customers:delete',
            'customers:edit', 'discounts:create', 'discounts:manage',
            'inventory:adjust', 'inventory:count',
            'inventory:locations_manage', 'inventory:transfer',
            'inventory:view', 'loyalty:manage', 'payments:refund',
            'products:create', 'products:crud', 'products:delete',
            'products:export', 'products:import', 'products:update',
            'promotions:apply', 'promotions:create', 'promotions:delete',
            'promotions:edit', 'reports:export', 'reports:schedule',
            'reports:view', 'sales:refund', 'sales:void',
            'shifts:view_any', 'staff:create', 'staff:edit_notes',
            'staff:read', 'staff:read_identity', 'staff:read_payroll',
            'staff:update', 'tables:create', 'tables:delete',
            'tables:edit', 'terminals:delete', 'terminals:edit',
            'terminals:register'
        )
    ),
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND CASE
        WHEN json_valid(permissions) THEN
            json_type(permissions) = 'array'
            AND NOT EXISTS (
                SELECT 1 FROM json_each(permissions) WHERE type <> 'text'
            )
            AND EXISTS (
                SELECT 1
                FROM json_each(permissions)
                WHERE value IN (
                    'audit:export', 'audit:view', 'customers:delete',
                    'customers:edit', 'discounts:create',
                    'discounts:manage', 'inventory:adjust',
                    'inventory:count', 'inventory:locations_manage',
                    'inventory:transfer', 'inventory:view',
                    'loyalty:manage', 'payments:refund', 'products:create',
                    'products:crud', 'products:delete', 'products:export',
                    'products:import', 'products:update',
                    'promotions:apply', 'promotions:create',
                    'promotions:delete', 'promotions:edit',
                    'reports:export', 'reports:schedule', 'reports:view',
                    'sales:refund', 'sales:void', 'shifts:view_any',
                    'staff:create', 'staff:edit_notes', 'staff:read',
                    'staff:read_identity', 'staff:read_payroll',
                    'staff:update', 'tables:create', 'tables:delete',
                    'tables:edit', 'terminals:delete', 'terminals:edit',
                    'terminals:register'
                )
            )
        ELSE 0
      END;
