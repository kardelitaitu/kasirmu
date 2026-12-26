-- 20261227_staff_assignment_backfill.sql
--
-- H3 residual, 2026-12-26: staff scope became deny-by-default for a caller
-- with NO assignment row. This migration is the other half of that decision —
-- without it the new refusal would lock out every legitimate account the
-- database never gave a row.
--
-- WHY ROW-LESS USERS EXIST AT ALL. Until now an absent assignment row was the
-- WIDEST reach the schema can express (spec 0048 ruling 5): `caller_staff_reach`
-- read it as "unrestricted", so a user the RBAC model knew least about was the
-- one able to rewrite anyone's staff record. That was an owner-blessed reading
-- of legacy data, not a grant — nothing ever wrote "global" on their behalf.
-- The policy now refuses that caller instead, and this backfill makes the
-- permissive reading unnecessary by giving every user a row.
--
-- WHY 'global' IS THE HONEST BACKFILL. A backfilled row must preserve the
-- reach the absent row already meant, or the migration would silently NARROW
-- privileges it was meant to preserve and lock real operators out of staff
-- management. `scope_type = 'organization'` with all/all dimensions is exactly
-- that reading: org-wide. No user's effective reach changes; only the way a
-- FUTURE absent row is judged changes (it now fails closed).
--
-- Idempotent by construction: the NOT EXISTS guard means a re-run or a drifted
-- re-apply inserts nothing.
INSERT INTO assignments (
    user_id,
    role_id,
    scope_mode,
    branch_scope,
    workspace_scope,
    scope_type,
    updated_at
)
SELECT
    u.id,
    u.role_id,
    'global',
    'all',
    'all',
    'organization',
    strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
FROM users u
WHERE NOT EXISTS (
    SELECT 1 FROM assignments a WHERE a.user_id = u.id
);
