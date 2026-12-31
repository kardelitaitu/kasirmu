import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import { GeneralLedgerScreen } from '@/features/settings/screens/GeneralLedgerScreen';
import type {
  LedgerAccount,
  LedgerBalanceSheet,
  LedgerIncomeStatement,
  LedgerMapping,
  TrialBalanceRow,
} from '@/api/ledger';
import salesFtl from '@/locales/sales.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';

// The ledger screen is the operator surface for checkout posting: seeding
// alone must not switch posting on, only an ACTIVE revenue mapping does,
// and a tender mapping without a method must be refused by the form (the
// fail-closed rule). These cases pin that behaviour at the screen, with
// the scoped IPC mocked at the api/ledger seam.

const api = vi.hoisted(() => ({
  listAccounts: vi.fn(),
  seedChart: vi.fn(),
  listMappings: vi.fn(),
  upsertMapping: vi.fn(),
  setMappingActive: vi.fn(),
  trialBalance: vi.fn(),
  incomeStatement: vi.fn(),
  balanceSheet: vi.fn(),
}));

vi.mock('@/api/ledger', () => ({
  listLedgerAccountsScoped: (token: string) => api.listAccounts(token),
  seedLedgerChartScoped: (token: string) => api.seedChart(token),
  listLedgerMappingsScoped: (token: string) => api.listMappings(token),
  upsertLedgerMappingScoped: (token: string, args: unknown) => api.upsertMapping(token, args),
  setLedgerMappingActiveScoped: (token: string, args: unknown) => api.setMappingActive(token, args),
  getLedgerTrialBalanceScoped: (token: string) => api.trialBalance(token),
  getLedgerIncomeStatementScoped: (token: string, start: string, end: string) =>
    api.incomeStatement(token, start, end),
  getLedgerBalanceSheetScoped: (token: string, asOf: string) => api.balanceSheet(token, asOf),
}));

const ws = vi.hoisted(() => ({ sessionToken: 'token-1' as string | null }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: ws.sessionToken }),
}));

const TOKEN = 'token-1';

// skipcq: JS-0067 -- ES module scope, not the global scope
function account(over: Partial<LedgerAccount>): LedgerAccount {
  return {
    id: 'acct-revenue',
    code: '4000',
    name: 'Sales revenue',
    accountType: 'revenue',
    currency: 'IDR',
    parentId: null,
    active: true,
    ...over,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function mapping(over: Partial<LedgerMapping>): LedgerMapping {
  return {
    id: 'map-revenue',
    currency: 'IDR',
    purpose: 'revenue',
    method: '',
    accountId: 'acct-revenue',
    active: true,
    ...over,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function trialRow(over: Partial<TrialBalanceRow>): TrialBalanceRow {
  return {
    accountId: 'acct-cash',
    accountCode: '1000',
    accountName: 'Cash',
    currency: 'IDR',
    debitMinor: 150000,
    creditMinor: 0,
    ...over,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function incomeStatement(over: Partial<LedgerIncomeStatement>): LedgerIncomeStatement {
  return {
    rows: [],
    totalRevenueMinor: 0,
    totalCostOfGoodsSoldMinor: 0,
    totalExpenseMinor: 0,
    netIncomeMinor: 0,
    currency: 'IDR',
    ...over,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function balanceSheet(over: Partial<LedgerBalanceSheet>): LedgerBalanceSheet {
  return {
    rows: [],
    totalAssetsMinor: 0,
    totalLiabilitiesMinor: 0,
    totalEquityMinor: 0,
    currentNetIncomeMinor: 0,
    totalLiabilitiesAndEquityMinor: 0,
    currency: 'IDR',
    ...over,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
async function renderScreen() {
  return renderInAct(withFluent(<GeneralLedgerScreen />, salesFtl, settingsFtl));
}

beforeEach(() => {
  vi.clearAllMocks();
  ws.sessionToken = TOKEN;
  api.listAccounts.mockResolvedValue([]);
  api.listMappings.mockResolvedValue([]);
  api.trialBalance.mockResolvedValue([]);
  api.incomeStatement.mockResolvedValue(incomeStatement({}));
  api.balanceSheet.mockResolvedValue(balanceSheet({}));
  api.seedChart.mockResolvedValue(16);
  api.upsertMapping.mockResolvedValue(mapping({}));
  api.setMappingActive.mockResolvedValue(true);
});

describe('GeneralLedgerScreen — reads', () => {
  it('shows the loading state while the three reads are in flight', async () => {
    const pending = new Promise(() => {});
    api.listAccounts.mockReturnValue(pending);
    api.listMappings.mockReturnValue(pending);
    api.trialBalance.mockReturnValue(pending);
    await renderScreen();
    expect(screen.getByText(/loading/i)).toBeInTheDocument();
  });

  it('without a session it reads nothing and every action is disabled', async () => {
    ws.sessionToken = null;
    await renderScreen();
    expect(screen.getByText(/no accounts yet/i)).toBeInTheDocument();
    expect(screen.getByText(/no mappings configured/i)).toBeInTheDocument();
    expect(screen.getByText(/no journals posted/i)).toBeInTheDocument();
    expect(screen.getByText(/posting is off/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /seed standard chart/i })).toBeDisabled();
    expect(screen.getByRole('button', { name: /save mapping/i })).toBeDisabled();
    expect(api.listAccounts).not.toHaveBeenCalled();
    expect(api.listMappings).not.toHaveBeenCalled();
    expect(api.trialBalance).not.toHaveBeenCalled();
    expect(api.incomeStatement).not.toHaveBeenCalled();
    expect(api.balanceSheet).not.toHaveBeenCalled();
  });

  it('renders chart, mappings and a balanced trial balance; posting is ON', async () => {
    api.listAccounts.mockResolvedValue([
      account({}),
      account({ id: 'acct-cash', code: '1000', name: 'Cash', accountType: 'asset', active: false }),
      account({ id: 'acct-odd', code: '9999', name: 'Odd class', accountType: 'mystery' }),
    ]);
    api.listMappings.mockResolvedValue([
      mapping({}),
      mapping({ id: 'map-tender', purpose: 'tender', method: 'cash', accountId: 'acct-cash', active: false }),
      mapping({ id: 'map-returns', purpose: 'returns', accountId: 'missing-acct' }),
      mapping({ id: 'map-odd', purpose: 'bogus', accountId: 'acct-odd', active: false }),
    ]);
    api.trialBalance.mockResolvedValue([
      trialRow({}),
      trialRow({
        accountId: 'acct-revenue',
        accountCode: '4000',
        accountName: 'Sales revenue',
        debitMinor: 0,
        creditMinor: 150000,
      }),
    ]);
    await renderScreen();
    expect(await screen.findByText(/posting is on/i)).toBeInTheDocument();
    expect(screen.getByText('Odd class')).toBeInTheDocument();
    expect(screen.getAllByText(/inactive/i).length).toBeGreaterThan(0);
    // A mapping whose account is gone shows the raw id, never a blank cell.
    expect(screen.getByText('missing-acct')).toBeInTheDocument();
    expect(screen.getByText(/debits equal credits/i)).toBeInTheDocument();
    expect(api.listAccounts).toHaveBeenCalledWith(TOKEN);
    expect(api.listMappings).toHaveBeenCalledWith(TOKEN);
    expect(api.trialBalance).toHaveBeenCalledWith(TOKEN);
  });

  it('an inactive revenue mapping leaves posting OFF and imbalance is named', async () => {
    api.listAccounts.mockResolvedValue([account({})]);
    api.listMappings.mockResolvedValue([mapping({ active: false })]);
    api.trialBalance.mockResolvedValue([trialRow({ creditMinor: 1 })]);
    await renderScreen();
    expect(await screen.findByText(/posting is off/i)).toBeInTheDocument();
    expect(screen.getByText(/debits and credits differ/i)).toBeInTheDocument();
  });

  it('a failed load surfaces an alert and keeps the empty states', async () => {
    api.listAccounts.mockRejectedValue(new Error('boom'));
    await renderScreen();
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.getByText(/no mappings configured/i)).toBeInTheDocument();
  });

  it('non-array payloads are treated as empty, not a crash', async () => {
    api.listAccounts.mockResolvedValue(null);
    api.listMappings.mockResolvedValue(null);
    api.trialBalance.mockResolvedValue(null);
    await renderScreen();
    expect(await screen.findByText(/no accounts yet/i)).toBeInTheDocument();
    expect(screen.getByText(/no journals posted/i)).toBeInTheDocument();
  });

  it('unmounting mid-load swallows the late rejection', async () => {
    let rejectLoad: (err: Error) => void = () => {};
    api.listAccounts.mockReturnValue(
      new Promise((_resolve, reject) => {
        rejectLoad = reject;
      }),
    );
    const view = await renderScreen();
    view.unmount();
    await act(async () => {
      rejectLoad(new Error('late'));
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});

describe('GeneralLedgerScreen — seed', () => {
  it('seeds, reports the created count and reloads the chart', async () => {
    api.listAccounts.mockResolvedValueOnce([]).mockResolvedValue([account({})]);
    await renderScreen();
    fireEvent.click(await screen.findByRole('button', { name: /seed standard chart/i }));
    expect(await screen.findByText(/16 accounts created/i)).toBeInTheDocument();
    expect(api.seedChart).toHaveBeenCalledWith(TOKEN);
    expect(await screen.findByText('Sales revenue')).toBeInTheDocument();
  });

  it('a failed seed surfaces an alert, no success notice', async () => {
    api.seedChart.mockRejectedValue(new Error('nope'));
    await renderScreen();
    fireEvent.click(await screen.findByRole('button', { name: /seed standard chart/i }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.queryByText(/accounts created/i)).not.toBeInTheDocument();
  });

  it('actions disable while a mutation is in flight', async () => {
    let resolveSeed: (n: number) => void = () => {};
    api.seedChart.mockReturnValue(
      new Promise<number>((resolve) => {
        resolveSeed = resolve;
      }),
    );
    await renderScreen();
    const seed = await screen.findByRole('button', { name: /seed standard chart/i });
    fireEvent.click(seed);
    await waitFor(() => expect(seed).toBeDisabled());
    await act(async () => {
      resolveSeed(0);
    });
    await waitFor(() => expect(seed).not.toBeDisabled());
  });
});

describe('GeneralLedgerScreen — mapping form', () => {
  beforeEach(() => {
    api.listAccounts.mockResolvedValue([
      account({}),
      account({ id: 'acct-cash', code: '1000', name: 'Cash', accountType: 'asset', active: false }),
    ]);
  });

  it('saves a revenue mapping with a null method and confirms it', async () => {
    await renderScreen();
    const save = await screen.findByRole('button', { name: /save mapping/i });
    expect(save).toBeDisabled();
    fireEvent.change(screen.getByLabelText(/account/i), { target: { value: 'acct-revenue' } });
    expect(save).not.toBeDisabled();
    fireEvent.click(save);
    expect(await screen.findByText(/mapping saved/i)).toBeInTheDocument();
    expect(api.upsertMapping).toHaveBeenCalledWith(TOKEN, {
      purpose: 'revenue',
      method: null,
      accountId: 'acct-revenue',
    });
  });

  it('inactive accounts are not offered as mapping targets', async () => {
    await renderScreen();
    await screen.findByRole('button', { name: /save mapping/i });
    expect(screen.queryByRole('option', { name: /1000 — Cash/i })).not.toBeInTheDocument();
    expect(screen.getByRole('option', { name: /4000 — Sales revenue/i })).toBeInTheDocument();
  });

  it('a tender mapping refuses an empty method, then trims the typed one', async () => {
    await renderScreen();
    await screen.findByRole('button', { name: /save mapping/i });
    fireEvent.change(screen.getByLabelText(/purpose/i), { target: { value: 'tender' } });
    fireEvent.change(screen.getByLabelText(/account/i), { target: { value: 'acct-revenue' } });
    const save = screen.getByRole('button', { name: /save mapping/i });
    expect(save).toBeDisabled();
    fireEvent.change(screen.getByLabelText(/tender method/i), { target: { value: '  cash  ' } });
    expect(save).not.toBeDisabled();
    fireEvent.click(save);
    await waitFor(() =>
      expect(api.upsertMapping).toHaveBeenCalledWith(TOKEN, {
        purpose: 'tender',
        method: 'cash',
        accountId: 'acct-revenue',
      }),
    );
  });

  it('saves a returns mapping with a null method', async () => {
    await renderScreen();
    await screen.findByRole('button', { name: /save mapping/i });
    fireEvent.change(screen.getByLabelText(/purpose/i), { target: { value: 'returns' } });
    fireEvent.change(screen.getByLabelText(/account/i), { target: { value: 'acct-revenue' } });
    fireEvent.click(screen.getByRole('button', { name: /save mapping/i }));
    await waitFor(() =>
      expect(api.upsertMapping).toHaveBeenCalledWith(TOKEN, {
        purpose: 'returns',
        method: null,
        accountId: 'acct-revenue',
      }),
    );
  });

  it('a failed save surfaces an alert', async () => {
    api.upsertMapping.mockRejectedValue(new Error('denied'));
    await renderScreen();
    await screen.findByRole('button', { name: /save mapping/i });
    fireEvent.change(screen.getByLabelText(/account/i), { target: { value: 'acct-revenue' } });
    fireEvent.click(screen.getByRole('button', { name: /save mapping/i }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });
});

describe('GeneralLedgerScreen — mapping toggle', () => {
  it('disables an active revenue mapping with a null method', async () => {
    api.listAccounts.mockResolvedValue([account({})]);
    api.listMappings.mockResolvedValue([mapping({})]);
    await renderScreen();
    fireEvent.click(await screen.findByRole('button', { name: /disable/i }));
    await waitFor(() =>
      expect(api.setMappingActive).toHaveBeenCalledWith(TOKEN, {
        purpose: 'revenue',
        method: null,
        active: false,
      }),
    );
  });

  it('enables an inactive tender mapping, preserving its method', async () => {
    api.listAccounts.mockResolvedValue([account({})]);
    api.listMappings.mockResolvedValue([
      mapping({ id: 'map-tender', purpose: 'tender', method: 'qris', active: false }),
    ]);
    await renderScreen();
    fireEvent.click(await screen.findByRole('button', { name: /^enable$/i }));
    await waitFor(() =>
      expect(api.setMappingActive).toHaveBeenCalledWith(TOKEN, {
        purpose: 'tender',
        method: 'qris',
        active: true,
      }),
    );
  });

  it('a failed toggle surfaces an alert', async () => {
    api.listAccounts.mockResolvedValue([account({})]);
    api.listMappings.mockResolvedValue([mapping({})]);
    api.setMappingActive.mockRejectedValue(new Error('denied'));
    await renderScreen();
    fireEvent.click(await screen.findByRole('button', { name: /disable/i }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });
});

describe('GeneralLedgerScreen — financial statements', () => {
  it('renders income and balance rows with totals, and reloads on every date change', async () => {
    api.incomeStatement.mockResolvedValue(
      incomeStatement({
        rows: [
          {
            accountId: 'acct-revenue',
            accountCode: '4000',
            accountName: 'Sales revenue',
            accountType: 'revenue',
            currency: 'IDR',
            balanceMinor: 500000,
          },
          {
            accountId: 'acct-rent',
            accountCode: '6100',
            accountName: 'Rent expense',
            accountType: 'expense',
            currency: 'IDR',
            balanceMinor: 125000,
          },
        ],
        totalRevenueMinor: 500000,
        totalExpenseMinor: 125000,
        netIncomeMinor: 375000,
      }),
    );
    api.balanceSheet.mockResolvedValue(
      balanceSheet({
        rows: [
          {
            accountId: 'acct-cash',
            accountCode: '1000',
            accountName: 'Cash drawer',
            accountType: 'asset',
            currency: 'IDR',
            balanceMinor: 375000,
          },
        ],
        totalAssetsMinor: 375000,
        currentNetIncomeMinor: 375000,
        totalLiabilitiesAndEquityMinor: 375000,
      }),
    );
    await renderScreen();
    // Both statement tables render their rows (not the empty states), the
    // balance row carries its class label, and the books-balance verdict shows.
    expect(await screen.findByText('Rent expense')).toBeInTheDocument();
    expect(screen.getByText('Cash drawer')).toBeInTheDocument();
    expect(screen.getByText('Asset')).toBeInTheDocument();
    expect(screen.getByText('Net income')).toBeInTheDocument();
    expect(screen.getByText(/the books balance/i)).toBeInTheDocument();
    expect(screen.queryByText(/no revenue or expense postings/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/no asset, liability, or equity postings/i)).not.toBeInTheDocument();
    expect(api.incomeStatement).toHaveBeenCalledWith(TOKEN, expect.any(String), expect.any(String));
    expect(api.balanceSheet).toHaveBeenCalledWith(TOKEN, expect.any(String));

    // Each date field reloads the statements with the new value.
    fireEvent.change(screen.getByLabelText('Period start'), { target: { value: '2026-01-01' } });
    await waitFor(() =>
      expect(api.incomeStatement).toHaveBeenCalledWith(TOKEN, '2026-01-01', expect.any(String)),
    );
    fireEvent.change(screen.getByLabelText('Period end'), { target: { value: '2026-01-31' } });
    await waitFor(() =>
      expect(api.incomeStatement).toHaveBeenCalledWith(TOKEN, '2026-01-01', '2026-01-31'),
    );
    fireEvent.change(screen.getByLabelText('Balance sheet as of'), {
      target: { value: '2026-02-15' },
    });
    await waitFor(() => expect(api.balanceSheet).toHaveBeenCalledWith(TOKEN, '2026-02-15'));
  });

  it('a failed statements load surfaces an alert and keeps the empty states', async () => {
    api.incomeStatement.mockRejectedValue(new Error('statements down'));
    await renderScreen();
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.getByText(/no revenue or expense postings/i)).toBeInTheDocument();
    expect(screen.getByText(/no asset, liability, or equity postings/i)).toBeInTheDocument();
  });
});
