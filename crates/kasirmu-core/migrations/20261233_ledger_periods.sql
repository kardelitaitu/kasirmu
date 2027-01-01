-- Accounting periods: close the books for a tenant/currency window.
--
-- A period is closed when closed_at is set; journal posting refuses to write a
-- journal whose posting date falls inside a closed window. Rows are keyed by the
-- window start so re-closing the same month updates it instead of duplicating.

CREATE TABLE IF NOT EXISTS ledger_periods (
    id          TEXT PRIMARY KEY,
    tenant_id   TEXT NOT NULL,
    currency    TEXT NOT NULL,
    starts_on   TEXT NOT NULL,
    ends_on     TEXT NOT NULL,
    closed_at   TEXT,
    closed_by   TEXT,
    CHECK (starts_on <= ends_on)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_ledger_periods_window
    ON ledger_periods (tenant_id, currency, starts_on);

CREATE INDEX IF NOT EXISTS idx_ledger_periods_closed
    ON ledger_periods (tenant_id, currency, closed_at, starts_on, ends_on);
