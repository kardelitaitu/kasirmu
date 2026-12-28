-- 20261228_preset_grant_repair.sql
--
-- Combined preset grant repair, 2026-12-28. Every grant below was
-- added to the preset table in `platform/core/src/rbac_presets.rs`
-- after that role was introduced, in commits that shipped no roles
-- migration. The preset table reaches only fresh installs and
-- explicit reseeds: nothing reseeds roles on startup, provisioning
-- replay early-returns before its seed step, and the authoritative
-- global identity DB of an existing install is never reseeded. An
-- install seeded before each grant landed is therefore missing it
-- on the preset row, however current its binary is. The Staff
-- `products:read` grant was repaired the same way earlier today
-- (20261228_staff_products_read_grant.sql); this file closes the
-- same gap for every remaining post-introduction preset grant, in
-- the order the grants landed:
--
--   Manager (20): loyalty view/earn/redeem/manage, locations
--     manage, products:crud, KDS view/update, staff identity /
--     payroll / notes, analytics, edit_cost, terminals:read,
--     memo:write, receivables view/create/collect/writeoff,
--     giftcards:redeem.
--   Admin (15): staff identity / payroll / notes, analytics,
--     edit_cost, terminals:read, memo:write, topology:write,
--     memo:stop, operator:impersonate, receivables
--     view/create/collect/writeoff, giftcards:redeem.
--   Staff (9): loyalty view/earn/redeem, KDS view/update,
--     receivables view/collect, giftcards:redeem, and the
--     temporary sales:override_price bundle grant (still in the
--     preset table; its scheduled revocation must ship its own
--     repair when it lands).
--   Auditor (2): payables:view, receivables:view.
--
-- SCOPE. Exact-id predicates touch only the built-in preset rows.
-- Authored custom roles are untouched, as are Owner (`*`) and the
-- empty Custom preset. A preset row that does not exist is not
-- created here, and grants removed from the preset table in the
-- past are not revoked here; both are separate decisions. A
-- hand-edited preset grant list keeps every grant it already has;
-- these statements only append missing keys.
--
-- DELIBERATE REMOVAL. No removal-tracking exists for preset grants,
-- and preset rows are seeder-owned: the role editor refuses preset
-- ids, and any explicit reseed overwrites the row from the preset
-- table wholesale. A grant absent from a preset row therefore
-- cannot be distinguished from one removed by hand-editing the
-- database, and re-appending it is consistent with the established
-- ownership model rather than an override of a recorded decision.
-- The accepted tradeoff: a hand-removed preset grant returns once,
-- on the next shell boot or store-DB open.
--
-- Idempotent by construction: each NOT LIKE guard means a re-run,
-- a drifted re-apply, or an install already reseeded from the
-- current preset changes nothing and never double-grants. The
-- empty-array case is spelled out so no leading comma is produced;
-- a permissions value that is not a JSON array shape is left alone
-- rather than rewritten. Data-only: no table, index or trigger, so
-- the schema surface pins are unchanged and the PG twin needs no
-- edit (the generator drops DML; a fresh PG schema seeds roles
-- from presets).

-- role-manager (20)

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["loyalty:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"loyalty:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"loyalty:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["loyalty:earn"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"loyalty:earn"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"loyalty:earn"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["loyalty:redeem"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"loyalty:redeem"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"loyalty:redeem"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["loyalty:manage"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"loyalty:manage"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"loyalty:manage"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["inventory:locations_manage"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"inventory:locations_manage"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"inventory:locations_manage"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["products:crud"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"products:crud"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"products:crud"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["kds:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"kds:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"kds:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["kds:update"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"kds:update"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"kds:update"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["staff:read_identity"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"staff:read_identity"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"staff:read_identity"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["staff:read_payroll"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"staff:read_payroll"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"staff:read_payroll"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["staff:edit_notes"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"staff:edit_notes"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"staff:edit_notes"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["analytics:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"analytics:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"analytics:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["products:edit_cost"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"products:edit_cost"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"products:edit_cost"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["terminals:read"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"terminals:read"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"terminals:read"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["memo:write"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"memo:write"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"memo:write"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:create"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:create"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:create"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:collect"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:collect"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:collect"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:writeoff"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:writeoff"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:writeoff"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["giftcards:redeem"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"giftcards:redeem"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-manager'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"giftcards:redeem"%';

-- role-admin (15)

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["staff:read_identity"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"staff:read_identity"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"staff:read_identity"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["staff:read_payroll"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"staff:read_payroll"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"staff:read_payroll"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["staff:edit_notes"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"staff:edit_notes"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"staff:edit_notes"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["analytics:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"analytics:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"analytics:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["products:edit_cost"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"products:edit_cost"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"products:edit_cost"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["terminals:read"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"terminals:read"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"terminals:read"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["memo:write"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"memo:write"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"memo:write"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["topology:write"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"topology:write"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"topology:write"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["memo:stop"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"memo:stop"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"memo:stop"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["operator:impersonate"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"operator:impersonate"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"operator:impersonate"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:create"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:create"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:create"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:collect"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:collect"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:collect"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:writeoff"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:writeoff"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:writeoff"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["giftcards:redeem"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"giftcards:redeem"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-admin'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"giftcards:redeem"%';

-- role-staff (9)

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["loyalty:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"loyalty:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"loyalty:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["loyalty:earn"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"loyalty:earn"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"loyalty:earn"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["loyalty:redeem"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"loyalty:redeem"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"loyalty:redeem"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["kds:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"kds:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"kds:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["kds:update"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"kds:update"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"kds:update"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:collect"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:collect"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:collect"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["giftcards:redeem"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"giftcards:redeem"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"giftcards:redeem"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["sales:override_price"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"sales:override_price"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-staff'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"sales:override_price"%';

-- role-auditor (2)

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["payables:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"payables:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-auditor'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"payables:view"%';

UPDATE roles
SET permissions = CASE
        WHEN trim(permissions) IN ('[]', '[ ]')
            THEN '["receivables:view"]'
        ELSE substr(trim(permissions), 1, length(trim(permissions)) - 1)
             || ',"receivables:view"]'
    END,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = 'role-auditor'
  AND trim(permissions) LIKE '[%]'
  AND permissions NOT LIKE '%"receivables:view"%';
