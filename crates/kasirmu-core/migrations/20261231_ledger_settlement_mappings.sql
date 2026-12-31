-- Widen ledger mapping purposes for AR/AP settlements (Phase 8, slice 6).
--
-- A settlement is a two-line journal. Collecting a receivable debits the tender
-- account the money arrived in and credits the receivable control account;
-- paying a payable debits the payable control account and credits the tender
-- account the money left from. Both control accounts are tenant/currency scoped
-- like every other mapping and carry an empty method.
--
-- SQLite cannot alter a CHECK constraint in place, so the table is rebuilt with
-- the wider purpose set and copied verbatim, exactly as the payout widening did.
CREATE TABLE ledger_account_mappings_new (
    id            TEXT PRIMARY KEY,
    tenant_id     TEXT NOT NULL,
    currency      TEXT NOT NULL CHECK (length(trim(currency)) > 0),
    purpose       TEXT NOT NULL CHECK (purpose IN ('revenue', 'returns', 'tender', 'expense', 'cash', 'receivable', 'payable')),
    method        TEXT NOT NULL DEFAULT '',
    account_id    TEXT NOT NULL REFERENCES ledger_accounts(id),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CHECK (
        (purpose = 'tender' AND length(trim(method)) > 0)
        OR (purpose IN ('revenue', 'returns', 'expense', 'cash', 'receivable', 'payable') AND method = '')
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
