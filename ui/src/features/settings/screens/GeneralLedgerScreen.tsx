/**
 * GeneralLedgerScreen — Settings → General Ledger.
 *
 * The operator surface for the ledger foundation: seed the standard chart of
 * accounts, inspect it, and wire the posting mappings that make checkout
 * posting switch on.
 *
 * The enable rule is the important copy: a tenant posts sale journals only
 * once an ACTIVE revenue mapping exists. Until then checkout behaves exactly
 * as before, so seeding the chart alone changes no money path. A configured
 * tenant is fail-closed — a missing tender mapping rolls the sale back rather
 * than half-posting, which is why the tender form refuses an empty method.
 *
 * Money on this screen is always minor units through the shared
 * `formatMoney`, so a zero-decimal currency cannot be shown wrong.
 *
 * Fluent-only copy: `settings-ledger-*` keys in settings.ftl + settings.id.ftl.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { Card } from '@/components/Card';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import {
  getLedgerBalanceSheetScoped,
  getLedgerIncomeStatementScoped,
  getLedgerJournalScoped,
  getLedgerTrialBalanceScoped,
  listLedgerAccountsScoped,
  listLedgerJournalsScoped,
  listLedgerMappingsScoped,
  reverseLedgerJournalScoped,
  seedLedgerChartScoped,
  setLedgerMappingActiveScoped,
  upsertLedgerMappingScoped,
  type LedgerAccount,
  type LedgerBalanceSheet,
  type LedgerIncomeStatement,
  type LedgerJournal,
  type LedgerJournalDetail,
  type LedgerMapping,
  type TrialBalanceRow,
} from '@/api/ledger';
import { formatMoney, type Money } from '@/types/domain';
import { l10nErrorMessage } from '@/utils/app-error';
import { asArray } from '@/utils/ipc-payload';
import './GeneralLedgerScreen.css';

/** Purposes a mapping may carry; tender additionally needs a method. */
const PURPOSES = [
  'revenue',
  'returns',
  'tender',
  'expense',
  'cash',
  'receivable',
  'payable',
  'cogs',
  'inventory',
  'tax',
] as const;
type Purpose = (typeof PURPOSES)[number];

/** Literal keys (not composed) so the bundle-parity gate can see each one. */
const PURPOSE_LABEL: Record<Purpose, string> = {
  revenue: 'settings-ledger-purpose-revenue',
  returns: 'settings-ledger-purpose-returns',
  tender: 'settings-ledger-purpose-tender',
  expense: 'settings-ledger-purpose-expense',
  cash: 'settings-ledger-purpose-cash',
  receivable: 'settings-ledger-purpose-receivable',
  payable: 'settings-ledger-purpose-payable',
  cogs: 'settings-ledger-purpose-cogs',
  inventory: 'settings-ledger-purpose-inventory',
  tax: 'settings-ledger-purpose-tax',
};

const ACCOUNT_TYPE_LABEL: Record<string, string> = {
  asset: 'settings-ledger-type-asset',
  liability: 'settings-ledger-type-liability',
  equity: 'settings-ledger-type-equity',
  revenue: 'settings-ledger-type-revenue',
  cost_of_goods_sold: 'settings-ledger-type-cogs',
  expense: 'settings-ledger-type-expense',
};

/** Today as a `YYYY-MM-DD` string in the machine's local zone. */
function todayIso(): string {
  const now = new Date();
  const month = String(now.getMonth() + 1).padStart(2, '0');
  const day = String(now.getDate()).padStart(2, '0');
  return `${now.getFullYear()}-${month}-${day}`;
}

/** Format one minor-unit amount in the account's own currency. */
function money(minor: number, currency: string): string {
  return formatMoney({ minor_units: minor, currency } as Money);
}

/** Settings → General Ledger. */
export function GeneralLedgerScreen() {
  const { sessionToken } = useWorkspace();
  const { l10n } = useLocalization();

  const [accounts, setAccounts] = useState<LedgerAccount[]>([]);
  const [mappings, setMappings] = useState<LedgerMapping[]>([]);
  const [trialBalance, setTrialBalance] = useState<TrialBalanceRow[]>([]);
  const [incomeStatement, setIncomeStatement] = useState<LedgerIncomeStatement | null>(null);
  const [balanceSheet, setBalanceSheet] = useState<LedgerBalanceSheet | null>(null);
  const [journals, setJournals] = useState<LedgerJournal[]>([]);
  const [selectedJournal, setSelectedJournal] = useState<LedgerJournalDetail | null>(null);
  const [reverseReason, setReverseReason] = useState('');
  const today = todayIso();
  const [startDate, setStartDate] = useState(`${today.slice(0, 8)}01`);
  const [endDate, setEndDate] = useState(today);
  const [asOfDate, setAsOfDate] = useState(today);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [purpose, setPurpose] = useState<Purpose>('revenue');
  const [method, setMethod] = useState('');
  const [accountId, setAccountId] = useState('');

  const load = useCallback(
    async (token: string) => {
      const [nextAccounts, nextMappings, nextTrialBalance, nextJournals] = await Promise.all([
        listLedgerAccountsScoped(token),
        listLedgerMappingsScoped(token),
        getLedgerTrialBalanceScoped(token),
        listLedgerJournalsScoped(token, { limit: 25 }),
      ]);
      setAccounts(asArray<LedgerAccount>(nextAccounts));
      setMappings(asArray<LedgerMapping>(nextMappings));
      setTrialBalance(asArray<TrialBalanceRow>(nextTrialBalance));
      setJournals(asArray<LedgerJournal>(nextJournals));
    },
    [],
  );

  useEffect(() => {
    if (!sessionToken) {
      setLoading(false);
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        await load(sessionToken);
      } catch (err) {
        if (!cancelled) setError(l10nErrorMessage(err, l10n));
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [sessionToken, load, l10n]);

  const loadStatements = useCallback(
    async (token: string, start: string, end: string, asOf: string) => {
      const [income, balance] = await Promise.all([
        getLedgerIncomeStatementScoped(token, start, end),
        getLedgerBalanceSheetScoped(token, asOf),
      ]);
      // The shared IPC mock answers unknown commands with `undefined`, so a
      // non-object answer is "no statement yet", never a crash.
      setIncomeStatement(income && Array.isArray(income.rows) ? income : null);
      setBalanceSheet(balance && Array.isArray(balance.rows) ? balance : null);
    },
    [],
  );

  useEffect(() => {
    if (!sessionToken) return;
    void loadStatements(sessionToken, startDate, endDate, asOfDate).catch((err) => {
      setError(l10nErrorMessage(err, l10n));
    });
  }, [sessionToken, loadStatements, startDate, endDate, asOfDate, l10n]);

  const totals = useMemo(() => {
    let debit = 0;
    let credit = 0;
    for (const row of trialBalance) {
      debit += row.debitMinor;
      credit += row.creditMinor;
    }
    return { debit, credit };
  }, [trialBalance]);

  const currency = accounts[0]?.currency ?? 'IDR';
  const postingEnabled = mappings.some((m) => m.purpose === 'revenue' && m.active);

  const run = useCallback(
    async (action: () => Promise<void>, successNotice?: string) => {
      if (!sessionToken) return;
      setBusy(true);
      setError(null);
      setNotice(null);
      try {
        await action();
        await load(sessionToken);
        if (successNotice) setNotice(successNotice);
      } catch (err) {
        setError(l10nErrorMessage(err, l10n));
      } finally {
        setBusy(false);
      }
    },
    [sessionToken, load, l10n],
  );

  const onSeed = () =>
    run(async () => {
      const created = await seedLedgerChartScoped(sessionToken ?? '');
      setNotice(l10n.getString('settings-ledger-seeded', { count: created }));
    });

  const onSaveMapping = () =>
    run(async () => {
      await upsertLedgerMappingScoped(sessionToken ?? '', {
        purpose,
        method: purpose === 'tender' ? method.trim() || null : null,
        accountId,
      });
    }, l10n.getString('settings-ledger-mapping-saved'));

  const onToggleMapping = (mapping: LedgerMapping) =>
    run(async () => {
      await setLedgerMappingActiveScoped(sessionToken ?? '', {
        purpose: mapping.purpose,
        method: mapping.purpose === 'tender' ? mapping.method : null,
        active: !mapping.active,
      });
    });

  const onInspectJournal = async (journalId: string) => {
    if (!sessionToken) return;
    setError(null);
    try {
      const detail = await getLedgerJournalScoped(sessionToken, journalId);
      setSelectedJournal(detail && Array.isArray(detail.lines) ? detail : null);
      setReverseReason('');
    } catch (err) {
      setError(l10nErrorMessage(err, l10n));
    }
  };

  const onReverseJournal = () =>
    run(async () => {
      if (!selectedJournal) return;
      const posted = await reverseLedgerJournalScoped(sessionToken ?? '', {
        journalId: selectedJournal.id,
        reason: reverseReason.trim() || null,
      });
      setNotice(
        l10n.getString(
          posted ? 'settings-ledger-reversed' : 'settings-ledger-already-reversed',
        ),
      );
      const detail = await getLedgerJournalScoped(sessionToken ?? '', selectedJournal.id);
      setSelectedJournal(detail && Array.isArray(detail.lines) ? detail : null);
      setReverseReason('');
    });

  const canSaveMapping = accountId !== '' && (purpose !== 'tender' || method.trim() !== '');

  return (
    <section className="settings-screen-placeholder general-ledger">
      <h1 className="settings-screen-placeholder-title">
        <Localized id="settings-nav-general-ledger">General Ledger</Localized>
      </h1>
      <p className="general-ledger-intro">
        <Localized id="settings-ledger-intro">
          Seed a standard chart of accounts, then map each journal purpose to an
          account. Checkout posting switches on as soon as an active revenue
          mapping exists.
        </Localized>
      </p>

      {error && (
        <p className="general-ledger-banner general-ledger-banner--error" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p className="general-ledger-banner general-ledger-banner--ok" role="status">
          {notice}
        </p>
      )}

      <Card shadow="sm" header={<h2><Localized id="settings-ledger-chart-title">Chart of accounts</Localized></h2>}>
        <div className="general-ledger-toolbar">
          <p className="general-ledger-hint">
            <Localized id="settings-ledger-chart-hint">
              Seeding is idempotent: existing accounts are kept exactly as they are.
            </Localized>
          </p>
          <button type="button" className="btn btn--secondary" onClick={onSeed} disabled={busy || !sessionToken}>
            <Localized id="settings-ledger-seed">Seed standard chart</Localized>
          </button>
        </div>
        {loading ? (
          <p className="general-ledger-hint"><Localized id="settings-ledger-loading">Loading…</Localized></p>
        ) : accounts.length === 0 ? (
          <p className="general-ledger-hint">
            <Localized id="settings-ledger-empty">
              No accounts yet. Seeding creates the 16-account standard chart.
            </Localized>
          </p>
        ) : (
          <table className="general-ledger-table">
            <thead>
              <tr>
                <th scope="col"><Localized id="settings-ledger-col-code">Code</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-name">Name</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-type">Class</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-status">Status</Localized></th>
              </tr>
            </thead>
            <tbody>
              {accounts.map((account) => (
                <tr key={account.id}>
                  <td className="general-ledger-code">{account.code}</td>
                  <td>{account.name}</td>
                  <td>
                    <Localized id={ACCOUNT_TYPE_LABEL[account.accountType] ?? 'settings-ledger-type-asset'}>
                      {account.accountType}
                    </Localized>
                  </td>
                  <td>
                    {account.active ? (
                      <Localized id="settings-ledger-active">Active</Localized>
                    ) : (
                      <Localized id="settings-ledger-inactive">Inactive</Localized>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Card>

      <Card shadow="sm" header={<h2><Localized id="settings-ledger-mappings-title">Posting mappings</Localized></h2>}>
        <p className="general-ledger-hint">
          {postingEnabled ? (
            <Localized id="settings-ledger-posting-on">
              Posting is ON for this store: completed sales write balanced journals.
            </Localized>
          ) : (
            <Localized id="settings-ledger-posting-off">
              Posting is OFF: no active revenue mapping, so checkout behaves as before.
            </Localized>
          )}
        </p>
        {mappings.length === 0 ? (
          <p className="general-ledger-hint">
            <Localized id="settings-ledger-mappings-empty">No mappings configured yet.</Localized>
          </p>
        ) : (
          <table className="general-ledger-table">
            <thead>
              <tr>
                <th scope="col"><Localized id="settings-ledger-col-purpose">Purpose</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-method">Tender method</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-account">Account</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-status">Status</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-actions">Actions</Localized></th>
              </tr>
            </thead>
            <tbody>
              {mappings.map((mapping) => (
                <tr key={mapping.id}>
                  <td>
                    <Localized id={PURPOSE_LABEL[mapping.purpose as Purpose] ?? 'settings-ledger-purpose-revenue'}>
                      {mapping.purpose}
                    </Localized>
                  </td>
                  <td>{mapping.method || '—'}</td>
                  <td className="general-ledger-code">
                    {accounts.find((a) => a.id === mapping.accountId)?.code ?? mapping.accountId}
                  </td>
                  <td>
                    {mapping.active ? (
                      <Localized id="settings-ledger-active">Active</Localized>
                    ) : (
                      <Localized id="settings-ledger-inactive">Inactive</Localized>
                    )}
                  </td>
                  <td>
                    <button
                      type="button"
                      className="btn btn--ghost"
                      onClick={() => void onToggleMapping(mapping)}
                      disabled={busy}
                    >
                      {mapping.active ? (
                        <Localized id="settings-ledger-disable">Disable</Localized>
                      ) : (
                        <Localized id="settings-ledger-enable">Enable</Localized>
                      )}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}

        <div className="general-ledger-form">
          <label className="general-ledger-field">
            <span><Localized id="settings-ledger-col-purpose">Purpose</Localized></span>
            <select
              value={purpose}
              onChange={(event) => setPurpose(event.target.value as Purpose)}
              aria-label={l10n.getString('settings-ledger-col-purpose')}
            >
              {PURPOSES.map((value) => (
                <option key={value} value={value}>
                  {l10n.getString(PURPOSE_LABEL[value])}
                </option>
              ))}
            </select>
          </label>
          {purpose === 'tender' && (
            <label className="general-ledger-field">
              <span><Localized id="settings-ledger-col-method">Tender method</Localized></span>
              <input
                type="text"
                value={method}
                onChange={(event) => setMethod(event.target.value)}
                placeholder="cash"
                aria-label={l10n.getString('settings-ledger-col-method')}
              />
            </label>
          )}
          <label className="general-ledger-field">
            <span><Localized id="settings-ledger-col-account">Account</Localized></span>
            <select
              value={accountId}
              onChange={(event) => setAccountId(event.target.value)}
              aria-label={l10n.getString('settings-ledger-col-account')}
            >
              <option value="">—</option>
              {accounts
                .filter((account) => account.active)
                .map((account) => (
                  <option key={account.id} value={account.id}>
                    {account.code} — {account.name}
                  </option>
                ))}
            </select>
          </label>
          <button
            type="button"
            className="btn btn--primary"
            onClick={() => void onSaveMapping()}
            disabled={busy || !canSaveMapping || !sessionToken}
          >
            <Localized id="settings-ledger-save-mapping">Save mapping</Localized>
          </button>
        </div>
      </Card>

      <Card shadow="sm" header={<h2><Localized id="settings-ledger-trial-title">Trial balance</Localized></h2>}>
        {trialBalance.length === 0 ? (
          <p className="general-ledger-hint">
            <Localized id="settings-ledger-trial-empty">No journals posted yet.</Localized>
          </p>
        ) : (
          <>
            <table className="general-ledger-table">
              <thead>
                <tr>
                  <th scope="col"><Localized id="settings-ledger-col-code">Code</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-name">Name</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-debit">Debit</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-credit">Credit</Localized></th>
                </tr>
              </thead>
              <tbody>
                {trialBalance.map((row) => (
                  <tr key={row.accountId}>
                    <td className="general-ledger-code">{row.accountCode}</td>
                    <td>{row.accountName}</td>
                    <td className="general-ledger-amount">{money(row.debitMinor, row.currency)}</td>
                    <td className="general-ledger-amount">{money(row.creditMinor, row.currency)}</td>
                  </tr>
                ))}
              </tbody>
              <tfoot>
                <tr>
                  <th scope="row" colSpan={2}><Localized id="settings-ledger-totals">Totals</Localized></th>
                  <td className="general-ledger-amount">{money(totals.debit, currency)}</td>
                  <td className="general-ledger-amount">{money(totals.credit, currency)}</td>
                </tr>
              </tfoot>
            </table>
            <p className="general-ledger-hint" role="status">
              {totals.debit === totals.credit ? (
                <Localized id="settings-ledger-balanced">Debits equal credits.</Localized>
              ) : (
                <Localized id="settings-ledger-unbalanced">Debits and credits differ — inspect the journals.</Localized>
              )}
            </p>
          </>
        )}
      </Card>

      <Card shadow="sm" header={<h2><Localized id="settings-ledger-journals-title">Journals</Localized></h2>}>
        <p className="general-ledger-hint">
          <Localized id="settings-ledger-journals-hint">
            Journals are immutable. A correction posts a mirrored reversal journal and
            leaves the original readable.
          </Localized>
        </p>
        {journals.length === 0 ? (
          <p className="general-ledger-hint">
            <Localized id="settings-ledger-journals-empty">No journals posted yet.</Localized>
          </p>
        ) : (
          <table className="general-ledger-table">
            <thead>
              <tr>
                <th scope="col"><Localized id="settings-ledger-col-date">Posted</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-source">Source</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-description">Description</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-actions">Actions</Localized></th>
              </tr>
            </thead>
            <tbody>
              {journals.map((journal) => (
                <tr key={journal.id}>
                  <td className="general-ledger-code">{journal.postedAt}</td>
                  <td>{journal.sourceType} · {journal.sourceId}</td>
                  <td>{journal.description}</td>
                  <td>
                    <button
                      type="button"
                      className="btn btn--ghost"
                      onClick={() => void onInspectJournal(journal.id)}
                      aria-label={l10n.getString('settings-ledger-inspect-journal', {
                        id: journal.id,
                      })}
                    >
                      <Localized id="settings-ledger-inspect">Inspect</Localized>
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}

        {selectedJournal && (
          <div className="general-ledger-journal">
            <h3 className="general-ledger-subtitle">
              <Localized id="settings-ledger-journal-lines-title">Journal lines</Localized>
            </h3>
            <p className="general-ledger-hint">{selectedJournal.id}</p>
            <table className="general-ledger-table">
              <thead>
                <tr>
                  <th scope="col"><Localized id="settings-ledger-col-code">Code</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-name">Name</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-direction">Side</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-amount">Amount</Localized></th>
                </tr>
              </thead>
              <tbody>
                {selectedJournal.lines.map((line, index) => (
                  <tr key={`${line.accountId}:${index}`}>
                    <td className="general-ledger-code">{line.accountCode}</td>
                    <td>{line.accountName}</td>
                    <td>
                      {line.direction === 'debit' ? (
                        <Localized id="settings-ledger-debit">Debit</Localized>
                      ) : (
                        <Localized id="settings-ledger-credit">Credit</Localized>
                      )}
                    </td>
                    <td className="general-ledger-amount">{money(line.amountMinor, line.currency)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {selectedJournal.sourceType !== 'reversal' && (
              <div className="general-ledger-form">
                <label className="general-ledger-field">
                  <span><Localized id="settings-ledger-reverse-reason">Reason (optional)</Localized></span>
                  <input
                    type="text"
                    value={reverseReason}
                    onChange={(event) => setReverseReason(event.target.value)}
                    aria-label={l10n.getString('settings-ledger-reverse-reason')}
                  />
                </label>
                <button
                  type="button"
                  className="btn btn--secondary"
                  onClick={() => void onReverseJournal()}
                  disabled={busy || !sessionToken}
                >
                  <Localized id="settings-ledger-reverse">Post reversal</Localized>
                </button>
              </div>
            )}
          </div>
        )}
      </Card>

      <Card shadow="sm" header={<h2><Localized id="settings-ledger-statements-title">Financial statements</Localized></h2>}>
        <div className="general-ledger-form general-ledger-dates">
          <label className="general-ledger-field">
            <span><Localized id="settings-ledger-period-start">Period start</Localized></span>
            <input
              type="date"
              value={startDate}
              onChange={(event) => setStartDate(event.target.value)}
              aria-label={l10n.getString('settings-ledger-period-start')}
            />
          </label>
          <label className="general-ledger-field">
            <span><Localized id="settings-ledger-period-end">Period end</Localized></span>
            <input
              type="date"
              value={endDate}
              onChange={(event) => setEndDate(event.target.value)}
              aria-label={l10n.getString('settings-ledger-period-end')}
            />
          </label>
          <label className="general-ledger-field">
            <span><Localized id="settings-ledger-as-of">Balance sheet as of</Localized></span>
            <input
              type="date"
              value={asOfDate}
              onChange={(event) => setAsOfDate(event.target.value)}
              aria-label={l10n.getString('settings-ledger-as-of')}
            />
          </label>
        </div>

        <h3 className="general-ledger-subtitle">
          <Localized id="settings-ledger-income-title">Income statement</Localized>
        </h3>
        {!incomeStatement || incomeStatement.rows.length === 0 ? (
          <p className="general-ledger-hint">
            <Localized id="settings-ledger-income-empty">No revenue or expense postings in this period.</Localized>
          </p>
        ) : (
          <table className="general-ledger-table">
            <thead>
              <tr>
                <th scope="col"><Localized id="settings-ledger-col-code">Code</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-name">Name</Localized></th>
                <th scope="col"><Localized id="settings-ledger-col-amount">Amount</Localized></th>
              </tr>
            </thead>
            <tbody>
              {incomeStatement.rows.map((row) => (
                <tr key={row.accountId}>
                  <td className="general-ledger-code">{row.accountCode}</td>
                  <td>{row.accountName}</td>
                  <td className="general-ledger-amount">{money(row.balanceMinor, row.currency)}</td>
                </tr>
              ))}
            </tbody>
            <tfoot>
              <tr>
                <th scope="row" colSpan={2}><Localized id="settings-ledger-revenue-total">Revenue</Localized></th>
                <td className="general-ledger-amount">
                  {money(incomeStatement.totalRevenueMinor, incomeStatement.currency)}
                </td>
              </tr>
              <tr>
                <th scope="row" colSpan={2}><Localized id="settings-ledger-cogs-total">Cost of goods sold</Localized></th>
                <td className="general-ledger-amount">
                  {money(incomeStatement.totalCostOfGoodsSoldMinor, incomeStatement.currency)}
                </td>
              </tr>
              <tr>
                <th scope="row" colSpan={2}><Localized id="settings-ledger-expense-total">Expenses</Localized></th>
                <td className="general-ledger-amount">
                  {money(incomeStatement.totalExpenseMinor, incomeStatement.currency)}
                </td>
              </tr>
              <tr>
                <th scope="row" colSpan={2}><Localized id="settings-ledger-net-income">Net income</Localized></th>
                <td className="general-ledger-amount">
                  {money(incomeStatement.netIncomeMinor, incomeStatement.currency)}
                </td>
              </tr>
            </tfoot>
          </table>
        )}

        <h3 className="general-ledger-subtitle">
          <Localized id="settings-ledger-balance-title">Balance sheet</Localized>
        </h3>
        {!balanceSheet || balanceSheet.rows.length === 0 ? (
          <p className="general-ledger-hint">
            <Localized id="settings-ledger-balance-empty">No asset, liability, or equity postings yet.</Localized>
          </p>
        ) : (
          <>
            <table className="general-ledger-table">
              <thead>
                <tr>
                  <th scope="col"><Localized id="settings-ledger-col-code">Code</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-name">Name</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-type">Class</Localized></th>
                  <th scope="col"><Localized id="settings-ledger-col-amount">Amount</Localized></th>
                </tr>
              </thead>
              <tbody>
                {balanceSheet.rows.map((row) => (
                  <tr key={row.accountId}>
                    <td className="general-ledger-code">{row.accountCode}</td>
                    <td>{row.accountName}</td>
                    <td>
                      <Localized id={ACCOUNT_TYPE_LABEL[row.accountType] ?? 'settings-ledger-type-asset'}>
                        {row.accountType}
                      </Localized>
                    </td>
                    <td className="general-ledger-amount">{money(row.balanceMinor, row.currency)}</td>
                  </tr>
                ))}
              </tbody>
              <tfoot>
                <tr>
                  <th scope="row" colSpan={3}><Localized id="settings-ledger-assets-total">Total assets</Localized></th>
                  <td className="general-ledger-amount">
                    {money(balanceSheet.totalAssetsMinor, balanceSheet.currency)}
                  </td>
                </tr>
                <tr>
                  <th scope="row" colSpan={3}><Localized id="settings-ledger-liabilities-total">Total liabilities</Localized></th>
                  <td className="general-ledger-amount">
                    {money(balanceSheet.totalLiabilitiesMinor, balanceSheet.currency)}
                  </td>
                </tr>
                <tr>
                  <th scope="row" colSpan={3}><Localized id="settings-ledger-equity-total">Total equity</Localized></th>
                  <td className="general-ledger-amount">
                    {money(balanceSheet.totalEquityMinor, balanceSheet.currency)}
                  </td>
                </tr>
                <tr>
                  <th scope="row" colSpan={3}>
                    <Localized id="settings-ledger-liabilities-equity-total">Liabilities, equity, and net income</Localized>
                  </th>
                  <td className="general-ledger-amount">
                    {money(balanceSheet.totalLiabilitiesAndEquityMinor, balanceSheet.currency)}
                  </td>
                </tr>
              </tfoot>
            </table>
            <p className="general-ledger-hint" role="status">
              {balanceSheet.totalAssetsMinor === balanceSheet.totalLiabilitiesAndEquityMinor ? (
                <Localized id="settings-ledger-balance-balanced">
                  Assets equal liabilities plus equity. The books balance.
                </Localized>
              ) : (
                <Localized id="settings-ledger-balance-unbalanced">
                  Assets do not equal liabilities plus equity — inspect the journals.
                </Localized>
              )}
            </p>
          </>
        )}
      </Card>
    </section>
  );
}
