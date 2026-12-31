-- Widen ledger mapping purposes for cost-of-goods and tax posting (Phase 8, slice 8).
--
-- A sale can now carry two additional balanced pairs: the cost of the goods it
-- moved (debit cost of goods sold, credit inventory) and the tax it collected
-- (credit tax payable out of the same tender debits). Both sides are opt-in
-- through these purposes, so a store that has not configured them keeps the
-- tender/revenue journal it posted before.
--
-- SQLite cannot alter a CHECK constraint in place, so the table is rebuilt with
-- the wider purpose set and copied verbatim, exactly as the payout and
-- settlement widenings did.
CREATE TABLE ledger_account_mappings_new (
    id            TEXT PRIMARY KEY,
    tenant_id     TEXT NOT NULL,
    currency      TEXT NOT NULL CHECK (length(trim(currency)) > 0),
    purpose       TEXT NOT NULL CHECK (purpose IN ('revenue', 'returns', 'tender', 'expense', 'cash', 'receivable', 'payable', 'cogs', 'inventory', 'tax')),
    method        TEXT NOT NULL DEFAULT '',
    account_id    TEXT NOT NULL REFERENCES ledger_accounts(id),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CHECK (
        (purpose = 'tender' AND length(trim(method)) > 0)
        OR (purpose IN ('revenue', 'returns', 'expense', 'cash', 'receivable', 'payable', 'cogs', 'inventory', 'tax') AND method = '')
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
