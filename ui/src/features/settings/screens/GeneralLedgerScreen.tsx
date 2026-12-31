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
 *
 * Split by concern, in this file so the screen-extraction class walk sees
 * every class name it renders: `useGeneralLedger` owns the reads (chart,
 * mappings, trial balance, journals and the dated financial statements),
 * the mutation runner and the banners; each card below owns one table (and,
 * for the mappings card, its form state). The screen itself only composes
 * them.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { Card } from '@/components/Card';
import { requiredLocalized } from '@/components/requiredLocalized';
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
  type LedgerJournalLine,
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
// skipcq: JS-0067 -- ES module scope, not the global scope
function todayIso(): string {
  const now = new Date();
  const month = String(now.getMonth() + 1).padStart(2, '0');
  const day = String(now.getDate()).padStart(2, '0');
  return `${now.getFullYear()}-${month}-${day}`;
}

/** Format one minor-unit amount in the account's own currency. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function money(minor: number, currency: string): string {
  return formatMoney({ minor_units: minor, currency } as Money);
}

/**
 * A journal detail read, normalised: the shared IPC mock answers unknown
 * commands with `undefined`, so a non-object answer (or one without its
 * lines) is "no journal inspected", never a crash.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function journalDetailOrNull(
  detail: LedgerJournalDetail | null | undefined,
): LedgerJournalDetail | null {
  return detail && Array.isArray(detail.lines) ? detail : null;
}

/**
 * Post the reversal for the inspected journal, report whether it posted
 * or was already reversed, then re-read the journal so the screen shows
 * its post-reversal state and clear the reason. Runs inside the hook's
 * `run`, which owns the session refusal, banners and reload.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
async function reverseSelectedJournal(args: {
  sessionToken: string;
  selectedJournal: LedgerJournalDetail | null;
  reverseReason: string;
  l10n: ReturnType<typeof useLocalization>['l10n'];
  setNotice: (notice: string) => void;
  setSelectedJournal: (detail: LedgerJournalDetail | null) => void;
  setReverseReason: (reason: string) => void;
}): Promise<void> {
  if (!args.selectedJournal) return;
  const posted = await reverseLedgerJournalScoped(args.sessionToken, {
    journalId: args.selectedJournal.id,
    reason: args.reverseReason.trim() || null,
  });
  args.setNotice(
    args.l10n.getString(
      posted ? 'settings-ledger-reversed' : 'settings-ledger-already-reversed',
    ),
  );
  const detail = await getLedgerJournalScoped(args.sessionToken, args.selectedJournal.id);
  args.setSelectedJournal(journalDetailOrNull(detail));
  args.setReverseReason('');
}

/**
 * Ledger reads and mutations for the screen.
 *
 * Every mutation goes through `run`: it refuses without a session (with the
 * shared auth-required copy, never a silent no-op), clears both banners,
 * reloads the chart/mappings/trial-balance reads after the write, and
 * surfaces failures through `l10nErrorMessage`. The statements reload
 * whenever their period/as-of dates change. The mappings form state is NOT
 * here — it belongs to the form that edits it.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function useGeneralLedger() {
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
    (async () => {
      try {
        await load(sessionToken);
      } catch (err) {
        if (!cancelled) setError(l10nErrorMessage(err, l10n));
      } finally {
        if (!cancelled) setLoading(false);
      }
    })().catch((err) => {
      // The inner catch already surfaces a load failure in the error
      // banner and the finally clears loading, so this outer arm can
      // only fire if that reporting itself throws. Record it rather
      // than swallowing it silently.
      console.error('GeneralLedgerScreen initial ledger load reporting failed', err);
    });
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
    loadStatements(sessionToken, startDate, endDate, asOfDate).catch((err) => {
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
      if (!sessionToken) {
        setError(requiredLocalized(l10n, 'pos-toast-auth-required'));
        return;
      }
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

  const onSaveMapping = (purpose: Purpose, method: string, accountId: string) =>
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
      setSelectedJournal(journalDetailOrNull(detail));
      setReverseReason('');
    } catch (err) {
      setError(l10nErrorMessage(err, l10n));
    }
  };

  const onReverseJournal = () =>
    run(() =>
      reverseSelectedJournal({
        sessionToken: sessionToken ?? '',
        selectedJournal,
        reverseReason,
        l10n,
        setNotice,
        setSelectedJournal,
        setReverseReason,
      }),
    );

  return {
    accounts,
    mappings,
    trialBalance,
    incomeStatement,
    balanceSheet,
    startDate,
    endDate,
    asOfDate,
    setStartDate,
    setEndDate,
    setAsOfDate,
    totals,
    currency,
    postingEnabled,
    loading,
    busy,
    error,
    notice,
    canAct: Boolean(sessionToken),
    onSeed,
    onSaveMapping,
    onToggleMapping,
    journals,
    selectedJournal,
    reverseReason,
    setReverseReason,
    onInspectJournal,
    onReverseJournal,
  };
}

interface ChartOfAccountsCardProps {
  accounts: LedgerAccount[];
  loading: boolean;
  busy: boolean;
  canAct: boolean;
  onSeed: () => void;
}

/** The chart of accounts, with the idempotent seed action. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function ChartOfAccountsCard({ accounts, loading, busy, canAct, onSeed }: ChartOfAccountsCardProps) {
  return (
    <Card shadow="sm" header={<h2><Localized id="settings-ledger-chart-title">Chart of accounts</Localized></h2>}>
      <div className="general-ledger-toolbar">
        <p className="general-ledger-hint">
          <Localized id="settings-ledger-chart-hint">
            Seeding is idempotent: existing accounts are kept exactly as they are.
          </Localized>
        </p>
        <button type="button" className="btn btn--secondary" onClick={onSeed} disabled={busy || !canAct}>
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
  );
}

interface MappingRowProps {
  mapping: LedgerMapping;
  accountCode: string;
  busy: boolean;
  canAct: boolean;
  onToggle: (mapping: LedgerMapping) => void;
}

/** One posting mapping, with its enable/disable toggle. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function MappingRow({ mapping, accountCode, busy, canAct, onToggle }: MappingRowProps) {
  return (
    <tr>
      <td>
        <Localized id={PURPOSE_LABEL[mapping.purpose as Purpose] ?? 'settings-ledger-purpose-revenue'}>
          {mapping.purpose}
        </Localized>
      </td>
      <td>{mapping.method || '—'}</td>
      <td className="general-ledger-code">{accountCode}</td>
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
          onClick={() => onToggle(mapping)}
          disabled={busy || !canAct}
        >
          {mapping.active ? (
            <Localized id="settings-ledger-disable">Disable</Localized>
          ) : (
            <Localized id="settings-ledger-enable">Enable</Localized>
          )}
        </button>
      </td>
    </tr>
  );
}

interface MappingFormProps {
  accounts: LedgerAccount[];
  busy: boolean;
  canAct: boolean;
  onSave: (purpose: Purpose, method: string, accountId: string) => void;
}

/**
 * The new-mapping form; it owns its field state. A tender mapping refuses
 * an empty method here (the save button stays disabled), matching the
 * fail-closed rule the header describes.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function MappingForm({ accounts, busy, canAct, onSave }: MappingFormProps) {
  const { l10n } = useLocalization();
  const [purpose, setPurpose] = useState<Purpose>('revenue');
  const [method, setMethod] = useState('');
  const [accountId, setAccountId] = useState('');

  const canSaveMapping = accountId !== '' && (purpose !== 'tender' || method.trim() !== '');

  return (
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
            placeholder={requiredLocalized(l10n, 'settings-ledger-method-placeholder')}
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
        onClick={() => onSave(purpose, method, accountId)}
        disabled={busy || !canSaveMapping || !canAct}
      >
        <Localized id="settings-ledger-save-mapping">Save mapping</Localized>
      </button>
    </div>
  );
}

interface PostingMappingsCardProps {
  accounts: LedgerAccount[];
  mappings: LedgerMapping[];
  postingEnabled: boolean;
  busy: boolean;
  canAct: boolean;
  onSave: (purpose: Purpose, method: string, accountId: string) => void;
  onToggle: (mapping: LedgerMapping) => void;
}

/** Posting mappings: whether posting is on, the configured rows, and the form. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function PostingMappingsCard({
  accounts,
  mappings,
  postingEnabled,
  busy,
  canAct,
  onSave,
  onToggle,
}: PostingMappingsCardProps) {
  return (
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
              <MappingRow
                key={mapping.id}
                mapping={mapping}
                accountCode={accounts.find((a) => a.id === mapping.accountId)?.code ?? mapping.accountId}
                busy={busy}
                canAct={canAct}
                onToggle={onToggle}
              />
            ))}
          </tbody>
        </table>
      )}

      <MappingForm accounts={accounts} busy={busy} canAct={canAct} onSave={onSave} />
    </Card>
  );
}

interface TrialBalanceCardProps {
  trialBalance: TrialBalanceRow[];
  totals: { debit: number; credit: number };
  currency: string;
}

/** The trial balance, with the debits-equal-credits verdict. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function TrialBalanceCard({ trialBalance, totals, currency }: TrialBalanceCardProps) {
  return (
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
  );
}

interface StatementDatesFormProps {
  startDate: string;
  endDate: string;
  asOfDate: string;
  onStartDateChange: (value: string) => void;
  onEndDateChange: (value: string) => void;
  onAsOfDateChange: (value: string) => void;
}

/** The statement period/as-of date fields; changing one reloads the reads. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function StatementDatesForm({
  startDate,
  endDate,
  asOfDate,
  onStartDateChange,
  onEndDateChange,
  onAsOfDateChange,
}: StatementDatesFormProps) {
  const { l10n } = useLocalization();

  return (
    <div className="general-ledger-form general-ledger-dates">
      <label className="general-ledger-field">
        <span><Localized id="settings-ledger-period-start">Period start</Localized></span>
        <input
          type="date"
          value={startDate}
          onChange={(event) => onStartDateChange(event.target.value)}
          aria-label={l10n.getString('settings-ledger-period-start')}
        />
      </label>
      <label className="general-ledger-field">
        <span><Localized id="settings-ledger-period-end">Period end</Localized></span>
        <input
          type="date"
          value={endDate}
          onChange={(event) => onEndDateChange(event.target.value)}
          aria-label={l10n.getString('settings-ledger-period-end')}
        />
      </label>
      <label className="general-ledger-field">
        <span><Localized id="settings-ledger-as-of">Balance sheet as of</Localized></span>
        <input
          type="date"
          value={asOfDate}
          onChange={(event) => onAsOfDateChange(event.target.value)}
          aria-label={l10n.getString('settings-ledger-as-of')}
        />
      </label>
    </div>
  );
}

interface IncomeStatementSectionProps {
  statement: LedgerIncomeStatement | null;
}

/** The income statement for the chosen period, with its totals. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function IncomeStatementSection({ statement }: IncomeStatementSectionProps) {
  return (
    <>
      <h3 className="general-ledger-subtitle">
        <Localized id="settings-ledger-income-title">Income statement</Localized>
      </h3>
      {!statement || statement.rows.length === 0 ? (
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
            {statement.rows.map((row) => (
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
                {money(statement.totalRevenueMinor, statement.currency)}
              </td>
            </tr>
            <tr>
              <th scope="row" colSpan={2}><Localized id="settings-ledger-cogs-total">Cost of goods sold</Localized></th>
              <td className="general-ledger-amount">
                {money(statement.totalCostOfGoodsSoldMinor, statement.currency)}
              </td>
            </tr>
            <tr>
              <th scope="row" colSpan={2}><Localized id="settings-ledger-expense-total">Expenses</Localized></th>
              <td className="general-ledger-amount">
                {money(statement.totalExpenseMinor, statement.currency)}
              </td>
            </tr>
            <tr>
              <th scope="row" colSpan={2}><Localized id="settings-ledger-net-income">Net income</Localized></th>
              <td className="general-ledger-amount">
                {money(statement.netIncomeMinor, statement.currency)}
              </td>
            </tr>
          </tfoot>
        </table>
      )}
    </>
  );
}

interface BalanceSheetSectionProps {
  statement: LedgerBalanceSheet | null;
}

/** The balance sheet as of the chosen date, with the balance verdict. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function BalanceSheetSection({ statement }: BalanceSheetSectionProps) {
  return (
    <>
      <h3 className="general-ledger-subtitle">
        <Localized id="settings-ledger-balance-title">Balance sheet</Localized>
      </h3>
      {!statement || statement.rows.length === 0 ? (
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
              {statement.rows.map((row) => (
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
                  {money(statement.totalAssetsMinor, statement.currency)}
                </td>
              </tr>
              <tr>
                <th scope="row" colSpan={3}><Localized id="settings-ledger-liabilities-total">Total liabilities</Localized></th>
                <td className="general-ledger-amount">
                  {money(statement.totalLiabilitiesMinor, statement.currency)}
                </td>
              </tr>
              <tr>
                <th scope="row" colSpan={3}><Localized id="settings-ledger-equity-total">Total equity</Localized></th>
                <td className="general-ledger-amount">
                  {money(statement.totalEquityMinor, statement.currency)}
                </td>
              </tr>
              <tr>
                <th scope="row" colSpan={3}>
                  <Localized id="settings-ledger-liabilities-equity-total">Liabilities, equity, and net income</Localized>
                </th>
                <td className="general-ledger-amount">
                  {money(statement.totalLiabilitiesAndEquityMinor, statement.currency)}
                </td>
              </tr>
            </tfoot>
          </table>
          <p className="general-ledger-hint" role="status">
            {statement.totalAssetsMinor === statement.totalLiabilitiesAndEquityMinor ? (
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
    </>
  );
}

interface JournalRowProps {
  journal: LedgerJournal;
  onInspect: (journalId: string) => Promise<void>;
}

/** One posted journal, with its inspect action. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function JournalRow({ journal, onInspect }: JournalRowProps) {
  const { l10n } = useLocalization();
  return (
    <tr>
      <td className="general-ledger-code">{journal.postedAt}</td>
      <td>{journal.sourceType} · {journal.sourceId}</td>
      <td>{journal.description}</td>
      <td>
        <button
          type="button"
          className="btn btn--ghost"
          onClick={() => {
            onInspect(journal.id).catch(() => {});
          }}
          aria-label={l10n.getString('settings-ledger-inspect-journal', {
            id: journal.id,
          })}
        >
          <Localized id="settings-ledger-inspect">Inspect</Localized>
        </button>
      </td>
    </tr>
  );
}

/** Column headings for the posted-journals table. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function JournalsTableHeader() {
  return (
    <thead>
      <tr>
        <th scope="col"><Localized id="settings-ledger-col-date">Posted</Localized></th>
        <th scope="col"><Localized id="settings-ledger-col-source">Source</Localized></th>
        <th scope="col"><Localized id="settings-ledger-col-description">Description</Localized></th>
        <th scope="col"><Localized id="settings-ledger-col-actions">Actions</Localized></th>
      </tr>
    </thead>
  );
}

interface JournalsTableProps {
  journals: LedgerJournal[];
  onInspect: (journalId: string) => Promise<void>;
}

/** The recent posted journals, newest first as the read returns them. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function JournalsTable({ journals, onInspect }: JournalsTableProps) {
  return (
    <table className="general-ledger-table">
      <JournalsTableHeader />
      <tbody>
        {journals.map((journal) => (
          <JournalRow key={journal.id} journal={journal} onInspect={onInspect} />
        ))}
      </tbody>
    </table>
  );
}

interface KeyedJournalLine {
  line: LedgerJournalLine;
  key: string;
}

/**
 * Lines carry no id of their own, so a line's stable identity is its
 * account, side, amount and currency. Identical lines (two equal charges
 * to one account) are disambiguated by occurrence, never by array index,
 * so reordering distinct lines keeps each row's identity.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function keyedJournalLines(lines: LedgerJournalLine[]): KeyedJournalLine[] {
  const seen = new Map<string, number>();
  return lines.map((line) => {
    const base = `${line.accountId}:${line.direction}:${line.amountMinor}:${line.currency}`;
    const occurrence = seen.get(base) ?? 0;
    seen.set(base, occurrence + 1);
    return { line, key: occurrence === 0 ? base : `${base}#${occurrence + 1}` };
  });
}

interface JournalLineRowProps {
  line: LedgerJournalLine;
}

/** One journal line: account, side and amount. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function JournalLineRow({ line }: JournalLineRowProps) {
  return (
    <tr>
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
  );
}

/** Column headings for the journal-lines table. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function JournalLinesTableHeader() {
  return (
    <thead>
      <tr>
        <th scope="col"><Localized id="settings-ledger-col-code">Code</Localized></th>
        <th scope="col"><Localized id="settings-ledger-col-name">Name</Localized></th>
        <th scope="col"><Localized id="settings-ledger-col-direction">Side</Localized></th>
        <th scope="col"><Localized id="settings-ledger-col-amount">Amount</Localized></th>
      </tr>
    </thead>
  );
}

interface JournalLinesTableProps {
  lines: LedgerJournalLine[];
}

/** The inspected journal's lines in posting order. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function JournalLinesTable({ lines }: JournalLinesTableProps) {
  return (
    <table className="general-ledger-table">
      <JournalLinesTableHeader />
      <tbody>
        {keyedJournalLines(lines).map(({ line, key }) => (
          <JournalLineRow key={key} line={line} />
        ))}
      </tbody>
    </table>
  );
}

interface ReversalControlsProps {
  reverseReason: string;
  busy: boolean;
  canAct: boolean;
  onReverse: () => Promise<void>;
  onReverseReasonChange: (value: string) => void;
}

/** The optional reason field and the post-reversal action. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function ReversalControls({
  reverseReason,
  busy,
  canAct,
  onReverse,
  onReverseReasonChange,
}: ReversalControlsProps) {
  const { l10n } = useLocalization();
  return (
    <div className="general-ledger-form">
      <label className="general-ledger-field">
        <span><Localized id="settings-ledger-reverse-reason">Reason (optional)</Localized></span>
        <input
          type="text"
          value={reverseReason}
          onChange={(event) => onReverseReasonChange(event.target.value)}
          aria-label={l10n.getString('settings-ledger-reverse-reason')}
        />
      </label>
      <button
        type="button"
        className="btn btn--secondary"
        onClick={() => {
          onReverse().catch(() => {});
        }}
        disabled={busy || !canAct}
      >
        <Localized id="settings-ledger-reverse">Post reversal</Localized>
      </button>
    </div>
  );
}

interface SelectedJournalDetailProps {
  journal: LedgerJournalDetail;
  reverseReason: string;
  busy: boolean;
  canAct: boolean;
  onReverse: () => Promise<void>;
  onReverseReasonChange: (value: string) => void;
}

/**
 * The inspected journal: its lines, plus the reversal controls unless it
 * is itself a reversal (a reversal is corrected by inspecting the
 * original, not by reversing the reversal from here).
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function SelectedJournalDetail({
  journal,
  reverseReason,
  busy,
  canAct,
  onReverse,
  onReverseReasonChange,
}: SelectedJournalDetailProps) {
  return (
    <div className="general-ledger-journal">
      <h3 className="general-ledger-subtitle">
        <Localized id="settings-ledger-journal-lines-title">Journal lines</Localized>
      </h3>
      <p className="general-ledger-hint">{journal.id}</p>
      <JournalLinesTable lines={journal.lines} />
      {journal.sourceType !== 'reversal' && (
        <ReversalControls
          reverseReason={reverseReason}
          busy={busy}
          canAct={canAct}
          onReverse={onReverse}
          onReverseReasonChange={onReverseReasonChange}
        />
      )}
    </div>
  );
}

interface JournalsCardProps {
  journals: LedgerJournal[];
  selectedJournal: LedgerJournalDetail | null;
  reverseReason: string;
  busy: boolean;
  canAct: boolean;
  onInspect: (journalId: string) => Promise<void>;
  onReverse: () => Promise<void>;
  onReverseReasonChange: (value: string) => void;
}

/** Posted journals: inspect one journal's lines, or post its reversal. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function JournalsCard({
  journals,
  selectedJournal,
  reverseReason,
  busy,
  canAct,
  onInspect,
  onReverse,
  onReverseReasonChange,
}: JournalsCardProps) {
  return (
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
        <JournalsTable journals={journals} onInspect={onInspect} />
      )}

      {selectedJournal && (
        <SelectedJournalDetail
          journal={selectedJournal}
          reverseReason={reverseReason}
          busy={busy}
          canAct={canAct}
          onReverse={onReverse}
          onReverseReasonChange={onReverseReasonChange}
        />
      )}
    </Card>
  );
}

interface FinancialStatementsCardProps {
  incomeStatement: LedgerIncomeStatement | null;
  balanceSheet: LedgerBalanceSheet | null;
  startDate: string;
  endDate: string;
  asOfDate: string;
  onStartDateChange: (value: string) => void;
  onEndDateChange: (value: string) => void;
  onAsOfDateChange: (value: string) => void;
}

/** Financial statements: the date fields, income statement and balance sheet. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function FinancialStatementsCard({
  incomeStatement,
  balanceSheet,
  startDate,
  endDate,
  asOfDate,
  onStartDateChange,
  onEndDateChange,
  onAsOfDateChange,
}: FinancialStatementsCardProps) {
  return (
    <Card shadow="sm" header={<h2><Localized id="settings-ledger-statements-title">Financial statements</Localized></h2>}>
      <StatementDatesForm
        startDate={startDate}
        endDate={endDate}
        asOfDate={asOfDate}
        onStartDateChange={onStartDateChange}
        onEndDateChange={onEndDateChange}
        onAsOfDateChange={onAsOfDateChange}
      />
      <IncomeStatementSection statement={incomeStatement} />
      <BalanceSheetSection statement={balanceSheet} />
    </Card>
  );
}

/** Settings → General Ledger. */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function GeneralLedgerScreen() {
  const ledger = useGeneralLedger();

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

      {ledger.error && (
        <p className="general-ledger-banner general-ledger-banner--error" role="alert">
          {ledger.error}
        </p>
      )}
      {ledger.notice && (
        <p className="general-ledger-banner general-ledger-banner--ok" role="status">
          {ledger.notice}
        </p>
      )}

      <ChartOfAccountsCard
        accounts={ledger.accounts}
        loading={ledger.loading}
        busy={ledger.busy}
        canAct={ledger.canAct}
        onSeed={ledger.onSeed}
      />
      <PostingMappingsCard
        accounts={ledger.accounts}
        mappings={ledger.mappings}
        postingEnabled={ledger.postingEnabled}
        busy={ledger.busy}
        canAct={ledger.canAct}
        onSave={ledger.onSaveMapping}
        onToggle={ledger.onToggleMapping}
      />
      <TrialBalanceCard
        trialBalance={ledger.trialBalance}
        totals={ledger.totals}
        currency={ledger.currency}
      />
      <JournalsCard
        journals={ledger.journals}
        selectedJournal={ledger.selectedJournal}
        reverseReason={ledger.reverseReason}
        busy={ledger.busy}
        canAct={ledger.canAct}
        onInspect={ledger.onInspectJournal}
        onReverse={ledger.onReverseJournal}
        onReverseReasonChange={ledger.setReverseReason}
      />
      <FinancialStatementsCard
        incomeStatement={ledger.incomeStatement}
        balanceSheet={ledger.balanceSheet}
        startDate={ledger.startDate}
        endDate={ledger.endDate}
        asOfDate={ledger.asOfDate}
        onStartDateChange={ledger.setStartDate}
        onEndDateChange={ledger.setEndDate}
        onAsOfDateChange={ledger.setAsOfDate}
      />
    </section>
  );
}
