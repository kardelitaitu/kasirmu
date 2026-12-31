// General-ledger API: chart of accounts, posting mappings, and statements.
//
// Bindings are generated from Rust (ui/src/api/generated/{desktop,tablet}.ts) —
// both shells register the same eight ledger commands with identical
// signatures. DTOs are re-exported here so screens never import the generated
// module directly.

import { commands } from './generated/tablet';
import type {
  LedgerAccountDto_Serialize,
  LedgerBalanceSheetDto,
  LedgerIncomeStatementDto,
  LedgerJournalDetailDto,
  LedgerJournalDto,
  LedgerJournalLineDto,
  LedgerMappingDto,
  ListLedgerJournalsArgs_Deserialize,
  ReverseLedgerJournalArgs_Deserialize,
  TrialBalanceDto,
  UpsertLedgerMappingArgs_Deserialize,
  SetLedgerMappingActiveArgs_Deserialize,
} from './generated/tablet';

/** One chart-of-accounts entry. */
export type LedgerAccount = LedgerAccountDto_Serialize;
/** One persisted posting mapping. */
export type { LedgerMappingDto as LedgerMapping };
/** One trial-balance row. */
export type { TrialBalanceDto as TrialBalanceRow };
/** Income statement totals and rows. */
export type { LedgerIncomeStatementDto as LedgerIncomeStatement };
/** Balance-sheet totals and rows. */
export type { LedgerBalanceSheetDto as LedgerBalanceSheet };
/** Arguments for creating or replacing one mapping. */
export type UpsertLedgerMappingArgs = UpsertLedgerMappingArgs_Deserialize;
/** Arguments for enabling or disabling one mapping. */
export type SetLedgerMappingActiveArgs = SetLedgerMappingActiveArgs_Deserialize;
/** One committed journal header. */
export type { LedgerJournalDto as LedgerJournal };
/** One committed journal with its account-resolved lines. */
export type { LedgerJournalDetailDto as LedgerJournalDetail };
/** One journal line. */
export type { LedgerJournalLineDto as LedgerJournalLine };
/** Pagination for the recent-journal list. */
export type ListLedgerJournalsArgs = ListLedgerJournalsArgs_Deserialize;
/** The journal to reverse and the optional operator reason. */
export type ReverseLedgerJournalArgs = ReverseLedgerJournalArgs_Deserialize;

/** List the store's chart of accounts. */
export const listLedgerAccountsScoped = (sessionToken: string): Promise<LedgerAccount[]> =>
  commands.listLedgerAccountsScoped(sessionToken);

/** Seed the standard chart of accounts; resolves to the number created. */
export const seedLedgerChartScoped = (sessionToken: string): Promise<number> =>
  commands.seedLedgerChartScoped(sessionToken);

/** List every posting mapping for the store, inactive included. */
export const listLedgerMappingsScoped = (sessionToken: string): Promise<LedgerMappingDto[]> =>
  commands.listLedgerMappingsScoped(sessionToken);

/** Create or replace one posting mapping. */
export const upsertLedgerMappingScoped = (
  sessionToken: string,
  args: UpsertLedgerMappingArgs,
): Promise<LedgerMappingDto> => commands.upsertLedgerMappingScoped(args, sessionToken);

/** Enable or disable one posting mapping. */
export const setLedgerMappingActiveScoped = (
  sessionToken: string,
  args: SetLedgerMappingActiveArgs,
): Promise<boolean> => commands.setLedgerMappingActiveScoped(args, sessionToken);

/** Debit and credit totals per account. */
export const getLedgerTrialBalanceScoped = (sessionToken: string): Promise<TrialBalanceDto[]> =>
  commands.getLedgerTrialBalanceScoped(sessionToken);

/** Income statement for an inclusive date period (YYYY-MM-DD). */
export const getLedgerIncomeStatementScoped = (
  sessionToken: string,
  startDate: string,
  endDate: string,
): Promise<LedgerIncomeStatementDto> =>
  commands.getLedgerIncomeStatementScoped(startDate, endDate, sessionToken);

/** Balance sheet as of an inclusive date (YYYY-MM-DD). */
export const getLedgerBalanceSheetScoped = (
  sessionToken: string,
  asOfDate: string,
): Promise<LedgerBalanceSheetDto> =>
  commands.getLedgerBalanceSheetScoped(asOfDate, sessionToken);


/** List committed journals for the store currency. */
export const listLedgerJournalsScoped = (
  sessionToken: string,
  args: ListLedgerJournalsArgs = {},
): Promise<LedgerJournalDto[]> => commands.listLedgerJournalsScoped(args, sessionToken);

/** Load one committed journal with its account codes. */
export const getLedgerJournalScoped = (
  sessionToken: string,
  journalId: string,
): Promise<LedgerJournalDetailDto | null> =>
  commands.getLedgerJournalScoped(journalId, sessionToken);

/** Post the reversal journal for one journal; false when already reversed. */
export const reverseLedgerJournalScoped = (
  sessionToken: string,
  args: ReverseLedgerJournalArgs,
): Promise<boolean> => commands.reverseLedgerJournalScoped(args, sessionToken);

