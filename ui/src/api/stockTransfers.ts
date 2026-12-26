// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same ten stock-transfer commands with identical signatures).
// Generated calls route through loggedInvoke. Do not hand-mirror these
// DTOs here. Response DTOs re-export the generated `_Serialize` shape.

import { commands } from './generated/tablet';
import type {
  ReceivedLineInput as GeneratedReceivedLineInput,
  StockTransferLine as GeneratedStockTransferLine,
  StockTransfer_Serialize,
  TransferWithLines_Serialize,
} from './generated/tablet';

/** A stock transfer between locations or terminals. */
export type StockTransfer = StockTransfer_Serialize;
/** A line item within a stock transfer. */
export type StockTransferLine = GeneratedStockTransferLine;
/** A stock transfer with its line items. */
export type TransferWithLines = TransferWithLines_Serialize;
/** Input for recording the received quantity of a transfer line. */
export type ReceivedLineInput = GeneratedReceivedLineInput;

/** Create a stock transfer in the session-scoped store. */
export const createStockTransfer = (
  sessionToken: string,
  sourceLocation: string | null,
  destinationLocation: string | null,
  sourceTerminalId: string | null,
  destinationTerminalId: string | null,
  notes: string,
  lines: StockTransferLine[],
): Promise<StockTransfer> =>
  commands.createStockTransferScoped(
    sessionToken,
    sourceLocation,
    destinationLocation,
    sourceTerminalId,
    destinationTerminalId,
    notes,
    lines,
  );

/** Get a stock transfer from the session-scoped store. */
export const getStockTransfer = (
  sessionToken: string,
  id: string,
): Promise<TransferWithLines | null> => commands.getStockTransferScoped(sessionToken, id);

/** List stock transfers from the session-scoped store. */
export const listStockTransfers = (sessionToken: string): Promise<StockTransfer[]> =>
  commands.listStockTransfersScoped(sessionToken);

/** List in-transit transfers with their line items in one batch request (avoids N+1). */
export const listInTransitTransfers = (sessionToken: string): Promise<TransferWithLines[]> =>
  commands.listInTransitTransfersScoped(sessionToken);

/** Get all line items for a transfer in the session-scoped store. */
export const getStockTransferLines = (
  sessionToken: string,
  transferId: string,
): Promise<StockTransferLine[]> => commands.getStockTransferLinesScoped(sessionToken, transferId);

/** Add a line item to a draft transfer in the session-scoped store. */
export const addStockTransferLine = (
  sessionToken: string,
  transferId: string,
  sku: string,
  productName: string,
  qty: number,
): Promise<StockTransferLine> =>
  commands.addStockTransferLineScoped(sessionToken, transferId, sku, productName, qty);

/** Remove a line item from a draft transfer in the session-scoped store. */
export const removeStockTransferLine = (sessionToken: string, lineId: string): Promise<void> =>
  commands.removeStockTransferLineScoped(sessionToken, lineId).then(() => undefined);

/** Mark a transfer as sent in the session-scoped store. */
export const sendStockTransfer = (sessionToken: string, id: string): Promise<StockTransfer> =>
  commands.sendStockTransferScoped(sessionToken, id);

/** Mark a transfer as received; the backend derives received_by from the session. */
export const receiveStockTransfer = (
  sessionToken: string,
  id: string,
  receivedLines: ReceivedLineInput[],
): Promise<StockTransfer> =>
  commands.receiveStockTransferScoped(sessionToken, id, receivedLines);

/** Cancel a transfer in the session-scoped store. */
export const cancelStockTransfer = (sessionToken: string, id: string): Promise<StockTransfer> =>
  commands.cancelStockTransferScoped(sessionToken, id);
