-- General ledger foundation: accounts, journal headers, and journal lines.
-- Posting APIs will validate balanced journals before inserting these rows.
CREATE TABLE IF NOT EXISTS ledger_accounts (
    id            TEXT PRIMARY KEY,
    tenant_id     TEXT NOT NULL,
    code          TEXT NOT NULL,
    name          TEXT NOT NULL,
    account_type  TEXT NOT NULL CHECK (account_type IN ('asset', 'liability', 'equity', 'revenue', 'cost_of_goods_sold', 'expense')),
    currency      TEXT NOT NULL CHECK (length(trim(currency)) > 0),
    parent_id     TEXT REFERENCES ledger_accounts(id),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, code)
);

CREATE TABLE IF NOT EXISTS ledger_journals (
    id            TEXT PRIMARY KEY,
    tenant_id     TEXT NOT NULL,
    source_type   TEXT NOT NULL CHECK (length(trim(source_type)) > 0),
    source_id     TEXT NOT NULL CHECK (length(trim(source_id)) > 0),
    description   TEXT NOT NULL DEFAULT '',
    currency      TEXT NOT NULL CHECK (length(trim(currency)) > 0),
    posted_at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (tenant_id, source_type, source_id)
);

CREATE TABLE IF NOT EXISTS ledger_lines (
    id            TEXT PRIMARY KEY,
    journal_id    TEXT NOT NULL REFERENCES ledger_journals(id),
    account_id    TEXT NOT NULL REFERENCES ledger_accounts(id),
    direction     TEXT NOT NULL CHECK (direction IN ('debit', 'credit')),
    amount_minor  INTEGER NOT NULL CHECK (amount_minor > 0),
    currency      TEXT NOT NULL CHECK (length(trim(currency)) > 0),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX IF NOT EXISTS idx_ledger_accounts_tenant ON ledger_accounts(tenant_id, code);
CREATE INDEX IF NOT EXISTS idx_ledger_journals_tenant_posted ON ledger_journals(tenant_id, posted_at, id);
CREATE INDEX IF NOT EXISTS idx_ledger_lines_journal ON ledger_lines(journal_id, id);
CREATE INDEX IF NOT EXISTS idx_ledger_lines_account ON ledger_lines(account_id, created_at, id);
