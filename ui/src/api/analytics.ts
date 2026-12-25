// ── Analytics (analytics:view — owner/admin/manager only) ──────────
//
// Specta (2026-12-25): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same two analytics commands). Generated calls route through
// loggedInvoke. Do not hand-mirror these DTOs here.

import { commands } from './generated/tablet';
import type {
  SaleCurrencyTotalDto,
  StaffAnalyticsDailyDto,
  StaffAnalyticsDto,
} from './generated/tablet';

/** Completed-sale totals for one currency (amounts in different currencies are not addable). */
export type SaleCurrencyTotal = SaleCurrencyTotalDto;
/** Per-staff analytics row (analytics:view). */
export type StaffAnalyticsRow = StaffAnalyticsDto;
/** Per-day series row for one staff member. */
export type StaffAnalyticsDailyRow = StaffAnalyticsDailyDto;

/**
 * Per-staff shift + sales summary for the session's store over
 * `[from, to]` (inclusive `YYYY-MM-DD`).
 */
export const getStaffAnalyticsScoped = (
  sessionToken: string,
  from: string,
  to: string,
): Promise<StaffAnalyticsRow[]> => commands.getStaffAnalyticsScoped(sessionToken, from, to);

/**
 * Per-day shift + sales series for one staff member over `[from, to]`
 * (inclusive `YYYY-MM-DD`).
 */
export const getStaffAnalyticsDailyScoped = (
  sessionToken: string,
  userId: string,
  from: string,
  to: string,
): Promise<StaffAnalyticsDailyRow[]> =>
  commands.getStaffAnalyticsDailyScoped(sessionToken, userId, from, to);
