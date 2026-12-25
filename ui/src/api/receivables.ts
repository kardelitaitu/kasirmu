// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same eight receivables commands with identical signatures). Generated
// calls route through loggedInvoke. Do not hand-mirror these DTOs here.
// Response DTOs re-export the generated `_Serialize` shape; argument
// types the `_Deserialize` shape. `Receivable.status` generates as
// `string` — the old hand union was narrower than the wire contract.

import { commands } from './generated/tablet';
import type {
  CreateReceivableArgs_Deserialize,
  CustomerAgingRow,
  CustomerReceivablesSummaryDto_Serialize,
  MoneyDto_Serialize,
  ReceivableAgingBucket,
  ReceivableAgingReport_Serialize,
  ReceivableDto_Serialize,
  RecordReceivablePaymentArgs_Deserialize,
} from './generated/tablet';

/** Flat money amount on the wire (snake_case `minor_units`). */
export type MoneyDto = MoneyDto_Serialize;
/** A receivable (customer debt / kasbon) record. */
export type Receivable = ReceivableDto_Serialize;
/** A customer's outstanding kasbon summary. */
export type CustomerReceivablesSummary = CustomerReceivablesSummaryDto_Serialize;
/** Arguments for creating a receivable. */
export type CreateReceivableArgs = CreateReceivableArgs_Deserialize;
/** Arguments for recording a receivable payment. */
export type RecordReceivablePaymentArgs = RecordReceivablePaymentArgs_Deserialize;
/** One currency's AR aging totals. */
export type { ReceivableAgingBucket, CustomerAgingRow };
/** AR aging report: one summary bucket per currency, never summed across. */
export type ReceivableAgingReport = ReceivableAgingReport_Serialize;

/** List receivables for the tenant. */
export const listReceivablesScoped = (sessionToken: string, status?: string): Promise<Receivable[]> =>
  commands.listReceivablesScoped(status ?? null, sessionToken);

/** List receivables for a specific customer. */
export const listCustomerReceivablesScoped = (
  sessionToken: string,
  customerId: string,
  status?: string,
): Promise<Receivable[]> =>
  commands.listCustomerReceivablesScoped(customerId, status ?? null, sessionToken);

/** Fetch one receivable by ID. */
export const getReceivableScoped = (
  sessionToken: string,
  receivableId: string,
): Promise<Receivable | null> => commands.getReceivableScoped(receivableId, sessionToken);

/** Get customer's outstanding kasbon summary. */
export const getCustomerReceivablesSummaryScoped = (
  sessionToken: string,
  customerId: string,
): Promise<CustomerReceivablesSummary> =>
  commands.getCustomerReceivablesSummaryScoped(customerId, sessionToken);

/** Create a receivable (extend debt / credit). */
export const createReceivableScoped = (
  sessionToken: string,
  args: CreateReceivableArgs,
): Promise<Receivable> => commands.createReceivableScoped(args, sessionToken);

/** Record repayment against a receivable. */
export const recordReceivablePaymentScoped = (
  sessionToken: string,
  args: RecordReceivablePaymentArgs,
): Promise<Receivable> => commands.recordReceivablePaymentScoped(args, sessionToken);

/** Write off an uncollectible receivable. */
export const writeOffReceivableScoped = (
  sessionToken: string,
  receivableId: string,
): Promise<Receivable> => commands.writeOffReceivableScoped(receivableId, sessionToken);

/** Get Accounts Receivable Aging Report. */
export const getArAgingReportScoped = (
  sessionToken: string,
  asOfDate?: string,
): Promise<ReceivableAgingReport> =>
  commands.getArAgingReportScoped(asOfDate ?? null, sessionToken);
