/**
 * Accounts Payable (Hutang / Beli Tempo) API client.
 *
 * Exposes session-scoped commands for managing vendor debts incurred from
 * purchase orders and stock receipts, recording payments/settlement,
 * and writing off unpayable debts.
 *
 * Specta migration: DTOs are generated from Rust
 * (generated/desktop.ts; desktop-only doors). Wire truth the hand
 * mirror got wrong: PayableDto is camelCase (`tenantId`, `supplierId`,
 * `poId`, `dueDate`, `isOverdue`, `createdAt`, …) — the snake_case
 * reading silently yielded undefined, so overdue badges/counts and
 * supplier names never rendered from real backend data. The aging
 * report was already camelCase and matches. RecordPayablePaymentArgs
 * `method` is required on the wire, not optional.
 */

import { commands } from './generated/desktop';
import type {
  CreatePayableArgs_Deserialize,
  MoneyDto_Serialize,
  PayableAgingBucket as GeneratedPayableAgingBucket,
  PayableAgingReport as GeneratedPayableAgingReport,
  PayableDto_Serialize,
  RecordPayablePaymentArgs_Deserialize,
  VendorAgingRow as GeneratedVendorAgingRow,
} from './generated/desktop';

/** Money amount (generated; minor_units + currency). */
export type MoneyDto = MoneyDto_Serialize;

export type PayableStatus = 'open' | 'partial' | 'paid' | 'written_off';

/** A vendor payable (generated, status narrowed). */
export type PayableDto = Omit<PayableDto_Serialize, 'status'> & { status: PayableStatus };

/** Arguments for creating a payable (generated). */
export type CreatePayableArgs = CreatePayableArgs_Deserialize;

/** Arguments for recording a payable payment (generated; method required). */
export type RecordPayablePaymentArgs = RecordPayablePaymentArgs_Deserialize;

/**
 * List all vendor payables, optionally filtered by status ('open', 'partial', 'paid', 'written_off').
 * Requires payables:view permission.
 */
export async function listPayablesScoped(
  sessionToken: string,
  status?: string,
): Promise<PayableDto[]> {
  return commands.listPayablesScoped(status || null, sessionToken) as Promise<PayableDto[]>;
}

/**
 * Create a new accounts payable (vendor debt) row.
 * Requires payables:create permission.
 */
export async function createPayableScoped(
  sessionToken: string,
  args: CreatePayableArgs,
): Promise<PayableDto> {
  return commands.createPayableScoped(args, sessionToken) as Promise<PayableDto>;
}

/**
 * Record a payment against an open or partial payable.
 * Requires payables:settle permission.
 */
export async function recordPayablePaymentScoped(
  sessionToken: string,
  args: RecordPayablePaymentArgs,
): Promise<PayableDto> {
  return commands.recordPayablePaymentScoped(args, sessionToken) as Promise<PayableDto>;
}

/**
 * Write off an unsettled payable debt (forgiveness/cancellation).
 * Requires payables:writeoff permission.
 */
export async function writeOffPayableScoped(
  sessionToken: string,
  payableId: string,
): Promise<PayableDto> {
  return commands.writeOffPayableScoped(payableId, sessionToken) as Promise<PayableDto>;
}

/** One aging bucket per currency (generated). */
export type PayableAgingBucket = GeneratedPayableAgingBucket;

/** Per-vendor aging row (generated). */
export type VendorAgingRow = GeneratedVendorAgingRow;

/** Accounts payable aging report (generated). */
export type PayableAgingReport = GeneratedPayableAgingReport;

/** Get Accounts Payable Aging Report. */
export const getApAgingReportScoped = (
  sessionToken: string,
  asOfDate?: string,
): Promise<PayableAgingReport> =>
  commands.getApAgingReportScoped(asOfDate ?? null, sessionToken);
