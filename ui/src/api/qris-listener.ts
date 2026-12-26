// Specta money slice 1 (2026-12-25): DTO types and command functions
// are generated from Rust (generated/tablet.ts; both shells register
// the same commands with identical signatures). Generated calls route
// through loggedInvoke. Do not hand-mirror these DTOs here.

import { commands } from './generated/tablet';
import type {
  QrisListenerStatusDto,
  QrisRecentPaymentDto_Serialize,
  SimulateQrisNotificationArgs_Deserialize,
} from './generated/tablet';

/** QRIS notification-listener status. */
export type QrisListenerStatus = QrisListenerStatusDto;
/** Parsed payment record extracted from a banking push alert. */
export type QrisRecentPayment = QrisRecentPaymentDto_Serialize;
/** Arguments for simulating a QRIS notification. */
export type SimulateQrisNotificationArgs = SimulateQrisNotificationArgs_Deserialize;

export async function getQrisListenerStatusScoped(
  sessionToken: string,
): Promise<QrisListenerStatus> {
  return commands.getQrisListenerStatusScoped(sessionToken);
}

export async function openQrisListenerSettingsScoped(sessionToken: string): Promise<void> {
  await commands.openQrisListenerSettingsScoped(sessionToken);
}

export async function simulateQrisNotificationScoped(
  sessionToken: string,
  args: SimulateQrisNotificationArgs,
): Promise<QrisRecentPayment | null> {
  return commands.simulateQrisNotificationScoped(sessionToken, args);
}
