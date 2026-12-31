/**
 * Dev-mock handlers — general-ledger domain.
 *
 * The eight `*_ledger_*_scoped` commands are scoped-only (no unscoped twin),
 * so the dispatcher's alias rule cannot invent them: before this module,
 * `invoke()` returned null in browser preview and GeneralLedgerScreen
 * silently rendered its failure path (the IPC-parity gate's dev-mock rule).
 *
 * The mock mirrors `crates/kasirmu-bridge/src/ledger.rs` over the core
 * ledger modules, at the fidelity a browser preview can honestly claim:
 *   - a fresh store has NO chart and NO mappings (the screen's empty states
 *     are the real first-run path, not an error);
 *   - seeding creates the same 16-account standard chart as
 *     `ledger_seed.rs::STANDARD_CHART`, with the same deterministic ids
 *     (`coa:default:IDR:<code>`), and is idempotent — a repeat call
 *     creates 0 and never rewrites an existing account;
 *   - mappings persist for the session, upsert by (purpose, method) with
 *     the bridge's deterministic id, reactivate on upsert, and refuse the
 *     same shapes `mapping_key` refuses (method on revenue/returns, no
 *     method on tender, unknown purpose) plus an account that is not an
 *     active chart entry, like `upsert_ledger_account_mapping`;
 *   - no journals ever post in the mock, so the trial balance is empty and
 *     both statements are zero rows in IDR (the bridge's default currency
 *     when the store has none configured) — with the bridge's date and
 *     period validation, so a bad range fails here the way it fails there.
 *
 * State is module-level and session-scoped, like the other handler modules;
 * a page reload is a fresh store.
 */

import type {
  LedgerAccount,
  LedgerBalanceSheet,
  LedgerIncomeStatement,
  LedgerMapping,
} from '../../api/ledger';
import type { MockHandler } from '../core/mockDispatcher';

/** The bridge's DEFAULT_TENANT_ID and fallback store currency. */
const TENANT_ID = 'default';
const CURRENCY = 'IDR';

/** `ledger_seed.rs::STANDARD_CHART`, verbatim: code, name, accountType. */
const STANDARD_CHART: ReadonlyArray<readonly [string, string, string]> = [
  ['1000', 'Cash on Hand', 'asset'],
  ['1010', 'Bank', 'asset'],
  ['1020', 'Card and QRIS Clearing', 'asset'],
  ['1100', 'Accounts Receivable', 'asset'],
  ['1200', 'Inventory', 'asset'],
  ['1500', 'Fixed Assets', 'asset'],
  ['2000', 'Accounts Payable', 'liability'],
  ['2100', 'Tax Payable', 'liability'],
  ['2200', 'Gift Card Liability', 'liability'],
  ['3000', "Owner's Equity", 'equity'],
  ['3100', 'Retained Earnings', 'equity'],
  ['4000', 'Sales Revenue', 'revenue'],
  ['4900', 'Sales Returns and Discounts', 'revenue'],
  ['5000', 'Cost of Goods Sold', 'cost_of_goods_sold'],
  ['6000', 'Operating Expenses', 'expense'],
  ['6100', 'Cash Payouts', 'expense'],
];

const mockAccounts: LedgerAccount[] = [];
const mockMappings: LedgerMapping[] = [];

/**
 * The bridge's `mapping_key`: normalise (purpose, method) or refuse with
 * the same messages, so the tender form's failure path is reachable here.
 */
function mappingKey(
  purpose: unknown,
  method: unknown,
): { purpose: string; method: string } {
  const cleanMethod = typeof method === 'string' ? method.trim() : '';
  const cleanPurpose = typeof purpose === 'string' ? purpose.trim().toLowerCase() : '';
  switch (cleanPurpose) {
    case 'revenue':
    case 'returns':
      if (cleanMethod !== '') {
        throw new Error('this purpose does not take a tender method');
      }
      return { purpose: cleanPurpose, method: '' };
    case 'tender':
      if (cleanMethod === '') {
        throw new Error('a tender mapping requires a payment method');
      }
      return { purpose: cleanPurpose, method: cleanMethod };
    default:
      throw new Error(
        `unknown ledger mapping purpose ${JSON.stringify(cleanPurpose)}: expected revenue, returns, or tender`,
      );
  }
}

/** The bridge's `day_start` validation: a real YYYY-MM-DD calendar date. */
function checkDate(value: unknown): string {
  const text = typeof value === 'string' ? value.trim() : '';
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  const parsed = match
    ? new Date(Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3])))
    : null;
  if (
    !match ||
    !parsed ||
    parsed.getUTCFullYear() !== Number(match[1]) ||
    parsed.getUTCMonth() !== Number(match[2]) - 1 ||
    parsed.getUTCDate() !== Number(match[3])
  ) {
    throw new Error(`invalid date ${JSON.stringify(value)}: expected YYYY-MM-DD`);
  }
  return text;
}

interface UpsertArgs {
  purpose?: unknown;
  method?: unknown;
  accountId?: unknown;
}

interface SetActiveArgs {
  purpose?: unknown;
  method?: unknown;
  active?: unknown;
}

export const ledgerHandlers: Record<string, MockHandler> = {
  // Ordered by code, like `list_accounts` (ORDER BY code, id).
  'list_ledger_accounts_scoped': () =>
    [...mockAccounts]
      .sort((a, b) => a.code.localeCompare(b.code) || a.id.localeCompare(b.id))
      .map((account) => ({ ...account })),

  // Idempotent and non-destructive, like `seed_chart_of_accounts`: an
  // existing code is left exactly as configured; only creations count.
  'seed_ledger_chart_scoped': () => {
    let created = 0;
    for (const [code, name, accountType] of STANDARD_CHART) {
      if (mockAccounts.some((account) => account.code === code)) continue;
      mockAccounts.push({
        id: `coa:${TENANT_ID}:${CURRENCY}:${code}`,
        code,
        name,
        accountType,
        currency: CURRENCY,
        parentId: null,
        active: true,
      });
      created += 1;
    }
    return created;
  },

  'list_ledger_mappings_scoped': () =>
    [...mockMappings]
      .sort(
        (a, b) =>
          a.purpose.localeCompare(b.purpose) || a.method.localeCompare(b.method),
      )
      .map((mapping) => ({ ...mapping })),

  // The dispatcher unwraps the `{ args, sessionToken }` envelope, so the
  // handler receives the UpsertLedgerMappingArgs object itself.
  'upsert_ledger_mapping_scoped': (args) => {
    const { purpose, method, accountId } = (args ?? {}) as UpsertArgs;
    const key = mappingKey(purpose, method);
    const account = mockAccounts.find(
      (entry) => entry.id === accountId && entry.active,
    );
    if (!account) {
      throw new Error(
        `ledger account ${JSON.stringify(accountId)} does not exist or is inactive for ${CURRENCY}`,
      );
    }
    const mapping: LedgerMapping = {
      id: `map:${TENANT_ID}:${CURRENCY}:${key.purpose}:${key.method}`,
      currency: CURRENCY,
      purpose: key.purpose,
      method: key.method,
      accountId: account.id,
      // The bridge always upserts active; re-saving a disabled mapping
      // reactivates it, exactly like the real ON CONFLICT update.
      active: true,
    };
    const existing = mockMappings.findIndex(
      (entry) => entry.purpose === key.purpose && entry.method === key.method,
    );
    if (existing >= 0) {
      mockMappings[existing] = mapping;
    } else {
      mockMappings.push(mapping);
    }
    return { ...mapping };
  },

  // Resolves to whether a mapping row actually changed, like the core
  // UPDATE's row count — an unknown key is false, not an error.
  'set_ledger_mapping_active_scoped': (args) => {
    const { purpose, method, active } = (args ?? {}) as SetActiveArgs;
    const key = mappingKey(purpose, method);
    const mapping = mockMappings.find(
      (entry) => entry.purpose === key.purpose && entry.method === key.method,
    );
    if (!mapping) return false;
    mapping.active = active === true;
    return true;
  },

  // No journals post in the mock, so there is nothing to total.
  'get_ledger_trial_balance_scoped': () => [],

  'get_ledger_income_statement_scoped': (args) => {
    const { startDate, endDate } = (args ?? {}) as {
      startDate?: unknown;
      endDate?: unknown;
    };
    const start = checkDate(startDate);
    const end = checkDate(endDate);
    if (end < start) {
      throw new Error(
        'the income statement period must end on or after its start',
      );
    }
    const statement: LedgerIncomeStatement = {
      rows: [],
      totalRevenueMinor: 0,
      totalCostOfGoodsSoldMinor: 0,
      totalExpenseMinor: 0,
      netIncomeMinor: 0,
      currency: CURRENCY,
    };
    return statement;
  },

  'get_ledger_balance_sheet_scoped': (args) => {
    const { asOfDate } = (args ?? {}) as { asOfDate?: unknown };
    checkDate(asOfDate);
    const sheet: LedgerBalanceSheet = {
      rows: [],
      totalAssetsMinor: 0,
      totalLiabilitiesMinor: 0,
      totalEquityMinor: 0,
      currentNetIncomeMinor: 0,
      totalLiabilitiesAndEquityMinor: 0,
      currency: CURRENCY,
    };
    return sheet;
  },
};
