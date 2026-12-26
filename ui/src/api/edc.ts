// ── EDC card-present payment terminal ──────────────────────────────
//
// Specta money slice 1 (2026-12-25): DTO types and command functions are
// generated from Rust. The shared surface imports generated/tablet.ts;
// the desktop-only unscoped status query uses generated/desktop.ts.
// Generated calls route through loggedInvoke. Do not hand-mirror these
// DTOs here. Response DTOs re-export the generated `_Serialize` shape;
// terminal create/update arguments re-export `_Deserialize`.
// `connectionType` / `transport` are plain strings on the wire — the old
// hand unions claimed a narrower contract than Rust enforces.

import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  CreateEdcTerminalArgs_Deserialize,
  EdcResultDto_Serialize,
  EdcSettlementDto_Serialize,
  EdcStatusDto,
  EdcTerminalDto_Serialize,
  TerminalStatus,
  UpdateEdcTerminalArgs_Deserialize,
} from './generated/tablet';

/** Terminal status discriminator (generated from `TerminalStatus`). */
export type EdcTerminalStatus = TerminalStatus;
/** Result of an EDC terminal status query. */
export type EdcStatus = EdcStatusDto;
/** Result of a card-present sale / refund / void / inquiry. */
export type EdcResult = EdcResultDto_Serialize;
/** Configured card terminal DTO. */
export type EdcTerminalDto = EdcTerminalDto_Serialize;
/** Arguments to create an EDC card terminal. */
export type CreateEdcTerminalDto = CreateEdcTerminalArgs_Deserialize;
/** Arguments to update an EDC card terminal. */
export type UpdateEdcTerminalDto = UpdateEdcTerminalArgs_Deserialize;
/** Result of an EDC batch settlement operation. */
export type EdcSettlementDto = EdcSettlementDto_Serialize;

/** Query an EDC terminal's current status (desktop-only unscoped door). */
export const edcTerminalStatus = (terminalId?: string | null): Promise<EdcStatus> =>
  desktopCommands.edcTerminalStatus(terminalId ?? null);

/** Session-scoped status query — pre-flight before tender. */
export const edcTerminalStatusScoped = (
  sessionToken: string,
  terminalId?: string | null,
): Promise<EdcStatus> =>
  commands.edcTerminalStatusScoped(sessionToken, terminalId ?? null);

/**
 * Process a card-present sale (authorize + capture).
 *
 * `amountMinor` is in the currency's minor units (e.g. cents for USD,
 * rupiah for IDR).
 */
export const edcSale = (
  sessionToken: string,
  amountMinor: number,
  currency: string,
  terminalId?: string | null,
  reference?: string | null,
): Promise<EdcResult> =>
  commands.edcSale(sessionToken, amountMinor, currency, terminalId ?? null, reference ?? null);

/** Refund a previously captured card transaction (SALES_REFUND). */
export const edcRefund = (
  sessionToken: string,
  transactionId: string,
  amountMinor: number,
  currency: string,
  terminalId?: string | null,
): Promise<EdcResult> =>
  commands.edcRefund(sessionToken, transactionId, amountMinor, currency, terminalId ?? null);

/** Void a pending authorisation before capture (SALES_VOID). */
export const edcVoid = (
  sessionToken: string,
  transactionId: string,
  terminalId?: string | null,
): Promise<EdcResult> =>
  commands.edcVoid(sessionToken, transactionId, terminalId ?? null);

/** Perform batch settlement on the EDC terminal (SALES_PROCESS or SETTINGS_EDIT). */
export const edcSettle = (
  sessionToken: string,
  terminalId?: string | null,
): Promise<EdcSettlementDto> =>
  commands.edcSettle(sessionToken, terminalId ?? null);

/** Query/reconcile transaction status by invoice reference (SALES_PROCESS). */
export const edcInquiry = (
  sessionToken: string,
  invoice: string,
  terminalId?: string | null,
): Promise<EdcResult> =>
  commands.edcInquiry(sessionToken, invoice, terminalId ?? null);

/** List configured card-payment terminals (SETTINGS_READ or SALES_PROCESS). */
export const listEdcTerminalsScoped = (
  sessionToken: string,
): Promise<EdcTerminalDto[]> =>
  commands.listEdcTerminalsScoped(sessionToken);

/** Create a new card-payment terminal (SETTINGS_EDIT). */
export const createEdcTerminalScoped = (
  sessionToken: string,
  args: CreateEdcTerminalDto,
): Promise<EdcTerminalDto> =>
  commands.createEdcTerminalScoped(sessionToken, args);

/** Update an existing card-payment terminal (SETTINGS_EDIT). */
export const updateEdcTerminalScoped = (
  sessionToken: string,
  args: UpdateEdcTerminalDto,
): Promise<EdcTerminalDto> =>
  commands.updateEdcTerminalScoped(sessionToken, args);

/** Delete a card-payment terminal (SETTINGS_EDIT). */
export const deleteEdcTerminalScoped = async (
  sessionToken: string,
  id: string,
): Promise<void> => {
  await commands.deleteEdcTerminalScoped(sessionToken, id);
};
