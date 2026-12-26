// ── Shift Management API ────────────────────────────────────────────
//
// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same eight shift commands with identical signatures). Generated
// calls route through loggedInvoke. Do not hand-mirror these DTOs
// here. The shift report now actually carries the core-computed
// cogs/gross-profit/margin fields the hand interface always claimed
// and the bridge DTO used to drop; `grossMarginPercent` generates as
// `number | null` (float wire shape).

import { commands } from './generated/tablet';
import type {
  CashPayoutDto as GeneratedCashPayoutDto,
  ShiftDto_Serialize,
  ShiftExpectedCashDto as GeneratedShiftExpectedCashDto,
  ShiftPaymentBreakdownDto as GeneratedShiftPaymentBreakdownDto,
  ShiftReportDto_Serialize,
  ShiftSalesByHourDto as GeneratedShiftSalesByHourDto,
} from './generated/tablet';

/** A cashier shift record with opening/closing balances and sales totals. */
export type ShiftDto = ShiftDto_Serialize;
/** A cash payout (safe drop) recorded against a shift. */
export type CashPayoutDto = GeneratedCashPayoutDto;
/** Comprehensive report for a single shift. */
export type ShiftReportDto = ShiftReportDto_Serialize;
/** Payment method totals within a shift. */
export type ShiftPaymentBreakdownDto = GeneratedShiftPaymentBreakdownDto;
/** Hourly sales totals within a shift. */
export type ShiftSalesByHourDto = GeneratedShiftSalesByHourDto;
/** The drawer expectation a close would store, without closing anything. */
export type ShiftExpectedCashDto = GeneratedShiftExpectedCashDto;

/** Open a shift (scoped — ADR #7). */
export const openShiftScoped = (
  sessionToken: string,
  openingBalanceMinor: number,
  terminalId?: string | null,
): Promise<ShiftDto> =>
  commands.openShiftScoped(sessionToken, { terminalId: terminalId ?? null, openingBalanceMinor });

/** Close a shift (scoped — ADR #7). */
export const closeShiftScoped = (
  sessionToken: string,
  id: string,
  closingBalanceMinor: number,
  notes?: string | null,
): Promise<ShiftDto> =>
  commands.closeShiftScoped(sessionToken, { id, closingBalanceMinor, notes: notes ?? null });

/** Get the active shift for the session user (scoped — ADR #7). */
export const getActiveShiftScoped = (sessionToken: string): Promise<ShiftDto | null> =>
  commands.getActiveShiftScoped(sessionToken);

/** List all shifts for the store resolved from a session token. ADR #7. */
export const listShiftsScoped = (sessionToken: string): Promise<ShiftDto[]> =>
  commands.listShiftsScoped(sessionToken);

/** Get a single shift in the store resolved from a session token. ADR #7. */
export const getShiftScoped = (sessionToken: string, id: string): Promise<ShiftDto | null> =>
  commands.getShiftScoped(id, sessionToken);

/** Record a cash payout (safe drop) against the session's open shift. ADR #7. */
export const createCashPayoutScoped = (
  sessionToken: string,
  shiftId: string,
  amountMinor: number,
  reason: string,
): Promise<CashPayoutDto> =>
  commands.createCashPayoutScoped({ shiftId, amountMinor, reason }, sessionToken);

/**
 * The drawer expectation a close WOULD store, without closing anything.
 * Refused once the shift is closed: its `expectedCashMinor` is final then.
 */
export const getShiftExpectedCashScoped = (
  sessionToken: string,
  id: string,
): Promise<ShiftExpectedCashDto> => commands.getShiftExpectedCashScoped(sessionToken, { id });

/** Get a comprehensive report for the session's shift. ADR #7. */
export const getShiftReportScoped = (sessionToken: string, shiftId: string): Promise<ShiftReportDto> =>
  commands.getShiftReportScoped(shiftId, sessionToken);
