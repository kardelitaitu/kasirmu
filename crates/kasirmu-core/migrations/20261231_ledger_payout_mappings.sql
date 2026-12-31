-- Widen ledger mapping purposes for cash payouts (Phase 8, slice 5).
--
-- A payout (safe drop) is a two-line journal: debit the expense account that
-- describes what the cash left for, credit the cash account the drawer pays
-- out of. Both are tenant/currency scoped like every other mapping, and both
-- carry an empty method because neither is a tender.
--
-- SQLite cannot alter a CHECK constraint in place, so the table is rebuilt
-- with the wider purpose set and copied verbatim. Column order, defaults,
-- foreign key and the unique tuple are unchanged; only the two CHECK clauses
-- and the index (recreated below) are restated.
CREATE TABLE ledger_account_mappings_new (
    id            TEXT PRIMARY KEY,
    tenant_id     TEXT NOT NULL,
    currency      TEXT NOT NULL CHECK (length(trim(currency)) > 0),
    purpose       TEXT NOT NULL CHECK (purpose IN ('revenue', 'returns', 'tender', 'expense', 'cash')),
    method        TEXT NOT NULL DEFAULT '',
    account_id    TEXT NOT NULL REFERENCES ledger_accounts(id),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CHECK (
        (purpose = 'tender' AND length(trim(method)) > 0)
        OR (purpose IN ('revenue', 'returns', 'expense', 'cash') AND method = '')
    ),
    UNIQUE (tenant_id, currency, purpose, method)
);

INSERT INTO ledger_account_mappings_new
    (id, tenant_id, currency, purpose, method, account_id, active, created_at, updated_at)
SELECT id, tenant_id, currency, purpose, method, account_id, active, created_at, updated_at
FROM ledger_account_mappings;

DROP TABLE ledger_account_mappings;

ALTER TABLE ledger_account_mappings_new RENAME TO ledger_account_mappings;

CREATE INDEX IF NOT EXISTS idx_ledger_account_mappings_lookup
    ON ledger_account_mappings(tenant_id, currency, purpose, method, active);
