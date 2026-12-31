/**
 * Dev-mock handlers — general-ledger domain.
 *
 * The eleven `*_ledger_*_scoped` commands are scoped-only (no unscoped twin),
 * so the dispatcher's alias rule cannot invent them: before this module,
 * `invoke()` returned null in browser preview and GeneralLedgerScreen
 * silently rendered its failure path (the IPC-parity gate's dev-mock rule).
 *
 * The mock mirrors `crates/kasirmu-bridge/src/ledger.rs` over the core
 * ledger modules, at the fidelity a browser preview can honestly claim:
 *   - a fresh store has NO chart, NO mappings and NO journals (the screen's
 *     empty states are the real first-run path, not an error);
 *   - seeding creates the same 16-account standard chart as
 *     `ledger_seed.rs::STANDARD_CHART`, with the same deterministic ids
 *     (`coa:default:IDR:<code>`), and is idempotent — a repeat call
 *     creates 0 and never rewrites an existing account;
 *   - mappings persist for the session, upsert by (purpose, method) with
 *     the bridge's deterministic id, reactivate on upsert, and refuse the
 *     same shapes `mapping_key` refuses (method on revenue/returns, no
 *     method on tender, unknown purpose) plus an account that is not an
 *     active chart entry, like `upsert_ledger_account_mapping`;
 *   - no sale journals post in the mock (mock checkout does not write the
 *     ledger), so the journal store starts empty like the chart, the trial
 *     balance is empty and both statements are zero rows in IDR (the
 *     bridge's default currency when the store has none configured) — with
 *     the bridge's date and period validation, so a bad range fails here
 *     the way it fails there;
 *   - journals live in memory in their detail shape, so list/get/reverse
 *     keep the core semantics (`ledger_journals.rs`): list is the
 *     posted-at/id-ordered page window with the bridge's limit clamp, get
 *     is null for an unknown id, and reverse posts the mirrored
 *     `reversal:{id}` journal once — false on a retry, refused for a
 *     reversal of a reversal or an unknown journal.
 *
 * State is module-level and session-scoped, like the other handler modules;
 * a page reload is a fresh store.
 */

import type {
  LedgerAccount,
  LedgerBalanceSheet,
  LedgerIncomeStatement,
  LedgerJournal,
  LedgerJournalDetail,
  LedgerJournalLine,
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
/** Committed journals in detail shape; list projects the header off these. */
const mockJournals: LedgerJournalDetail[] = [];

/**
 * The bridge's `mapping_key`: normalise (purpose, method) or refuse with
 * the same messages, so the tender form's failure path is reachable here.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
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
// skipcq: JS-0067 -- ES module scope, not the global scope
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

interface ListJournalsArgs {
  limit?: unknown;
  offset?: unknown;
}

interface GetJournalArgs {
  journalId?: unknown;
}

interface ReverseJournalArgs {
  journalId?: unknown;
  reason?: unknown;
}

/** Header projection for the list, like `LedgerJournalDto::from_summary`. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function journalHeader(journal: LedgerJournalDetail): LedgerJournal {
  return {
    id: journal.id,
    sourceType: journal.sourceType,
    sourceId: journal.sourceId,
    description: journal.description,
    currency: journal.currency,
    postedAt: journal.postedAt,
  };
}

/** A copy, so a caller mutating lines cannot rewrite the stored journal. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function journalDetail(journal: LedgerJournalDetail): LedgerJournalDetail {
  return { ...journal, lines: journal.lines.map((line) => ({ ...line })) };
}

/** Bridge pagination: limit defaults to 50 and clamps to [1, 200]. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function pageWindow(args: ListJournalsArgs): { limit: number; offset: number } {
  const limit =
    typeof args.limit === 'number' && Number.isFinite(args.limit)
      ? Math.min(200, Math.max(1, Math.floor(args.limit)))
      : 50;
  const offset =
    typeof args.offset === 'number' && Number.isFinite(args.offset)
      ? Math.max(0, Math.floor(args.offset))
      : 0;
  return { limit, offset };
}

/** The journal a reversal may post against, or the bridge's refusal. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function reversibleJournal(journalId: unknown): LedgerJournalDetail {
  const original = mockJournals.find((entry) => entry.id === journalId);
  if (!original) {
    throw new Error(
      `ledger journal ${JSON.stringify(journalId)} does not exist`,
    );
  }
  if (original.sourceType === 'reversal') {
    throw new Error(
      `ledger journal ${original.id} is a reversal and cannot be reversed again`,
    );
  }
  return original;
}

/** The mirrored journal a reversal posts, lines flipped debit/credit. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function reversalJournal(
  original: LedgerJournalDetail,
  reversalId: string,
  reason: unknown,
): LedgerJournalDetail {
  const cleanReason = typeof reason === 'string' ? reason.trim() : '';
  const reasonSuffix = cleanReason === '' ? '' : `: ${cleanReason}`;
  const lines: LedgerJournalLine[] = original.lines.map((line) => ({
    ...line,
    direction: line.direction === 'debit' ? 'credit' : 'debit',
  }));
  return {
    id: reversalId,
    tenantId: original.tenantId,
    sourceType: 'reversal',
    sourceId: original.id,
    description: `Reversal of ${original.sourceType} ${original.sourceId}${reasonSuffix}`,
    currency: original.currency,
    postedAt: new Date().toISOString(),
    lines,
  };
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

  // No sale journals post in the mock, so there is nothing to total.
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

  // Page window over the in-memory journals for the store currency, in the
  // core list order (`ORDER BY posted_at, id` in `list_journals`), headers
  // only. The dispatcher unwraps the `{ args, sessionToken }` envelope.
  'list_ledger_journals_scoped': (args) => {
    const { limit, offset } = pageWindow((args ?? {}) as ListJournalsArgs);
    return [...mockJournals]
      .filter((journal) => journal.currency === CURRENCY)
      .sort(
        (a, b) =>
          a.postedAt.localeCompare(b.postedAt) || a.id.localeCompare(b.id),
      )
      .slice(offset, offset + limit)
      .map(journalHeader);
  },

  // No `args` envelope on this command, so the dispatcher hands over the
  // whole `{ journalId, sessionToken }` payload. An unknown id is null,
  // like `journal_detail` returning Ok(None) — not an error.
  'get_ledger_journal_scoped': (args) => {
    const { journalId } = (args ?? {}) as GetJournalArgs;
    const journal = mockJournals.find((entry) => entry.id === journalId);
    return journal ? journalDetail(journal) : null;
  },

  // Mirrors `reverse_journal`: the mirrored journal posts under the stable
  // `reversal:{id}` identity, so a retry is false rather than a second
  // posting; an unknown journal and a reversal of a reversal are refused.
  'reverse_ledger_journal_scoped': (args) => {
    const { journalId, reason } = (args ?? {}) as ReverseJournalArgs;
    const original = reversibleJournal(journalId);
    const reversalId = `reversal:${original.id}`;
    if (mockJournals.some((entry) => entry.id === reversalId)) {
      return false;
    }
    mockJournals.push(reversalJournal(original, reversalId, reason));
    return true;
  },
};
