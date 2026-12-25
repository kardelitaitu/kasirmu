/**
 * QRIS Auto — dynamic Midtrans QRIS charge + settlement polling.
 *
 * Specta money slice 1 (2026-12-25): DTO types and command functions are
 * generated from Rust (generated/tablet.ts; both shells register the
 * same commands with identical signatures). Generated calls route
 * through loggedInvoke. Do not hand-mirror these DTOs here.
 *
 * The charge resolves when the QR EXISTS — `status: 'qr_issued'` is the
 * two-phase contract (PAY-6): nobody has paid yet. Settlement arrives
 * asynchronously through the cloud webhook; the UI observes it via
 * `qrisAutoStatusScoped` and, on `settled`, triggers the existing sync
 * pull so the queued `finalize_sale` lands immediately.
 */
import { commands } from './generated/tablet';
import type {
  QrisAutoChargeArgs_Deserialize,
  QrisAutoChargeDto_Serialize,
  QrisAutoStatusArgs as GeneratedQrisAutoStatusArgs,
  QrisAutoStatusDto,
} from './generated/tablet';

/** Arguments for `qris_auto_charge_scoped`. */
export type QrisAutoChargeArgs = QrisAutoChargeArgs_Deserialize;
/** IPC view of the cloud charge response — ISSUED, not paid. */
export type QrisAutoChargeResult = QrisAutoChargeDto_Serialize;
/** Arguments for `qris_auto_status_scoped` (wrapped as `{ orderId }`). */
export type QrisAutoStatusArgs = GeneratedQrisAutoStatusArgs;
/** IPC view of the cloud status poll. */
export type QrisAutoStatusResult = QrisAutoStatusDto;

/** Issue a dynamic QRIS charge for a sale (scoped — ADR #7). */
export const qrisAutoChargeScoped = (
  sessionToken: string,
  args: QrisAutoChargeArgs,
): Promise<QrisAutoChargeResult> =>
  commands.qrisAutoChargeScoped(sessionToken, args);

/** Poll one charge's settlement status (scoped — ADR #7). */
export const qrisAutoStatusScoped = (
  sessionToken: string,
  orderId: string,
): Promise<QrisAutoStatusResult> =>
  commands.qrisAutoStatusScoped(sessionToken, { orderId });
