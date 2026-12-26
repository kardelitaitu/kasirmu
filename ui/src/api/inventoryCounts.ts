// ── Physical Inventory / Stock Counting ─────────────────────────────
//
// Specta migration: DTOs are generated from Rust (generated/tablet.ts;
// both shells register the same ten doors). Response shapes re-export
// the generated `_Serialize` type; argument shapes the `_Deserialize`
// type where serde defaults make fields optional. The status /
// count_type narrowings are kept as documented UI-side intersections
// over the generated strings. Generated calls route through
// loggedInvoke; wrapper signatures are preserved.

import { commands } from './generated/tablet';
import type {
  AddCountLineArgs as GeneratedAddCountLineArgs,
  CompleteStockCountArgs as GeneratedCompleteStockCountArgs,
  CreateStockCountArgs as GeneratedCreateStockCountArgs,
  RemoveCountLineArgs as GeneratedRemoveCountLineArgs,
  StockAdjustmentDto_Serialize,
  StockCountDto_Serialize,
  StockCountLineDto_Serialize,
  UpdateCountLineArgs_Deserialize,
} from './generated/tablet';

/** A physical stock count session (generated, status/count_type narrowed). */
export type StockCountDto = Omit<StockCountDto_Serialize, 'status' | 'count_type'> & {
  status: 'draft' | 'in_progress' | 'completed' | 'cancelled';
  count_type: 'full' | 'cyclic' | 'spot';
};

/** A single line within a stock count (generated). */
export type StockCountLineDto = StockCountLineDto_Serialize;

/** A stock adjustment resulting from a count or manual correction (generated). */
export type StockAdjustmentDto = StockAdjustmentDto_Serialize;

/** Arguments for creating a new stock count. The actor is session-derived (generated). */
export type CreateStockCountArgs = GeneratedCreateStockCountArgs;

/** Arguments for adding a line to a stock count (generated). */
export type AddCountLineArgs = GeneratedAddCountLineArgs;

/** Arguments for updating a stock count line's counted quantity (generated). */
export type UpdateCountLineArgs = UpdateCountLineArgs_Deserialize;

/** Arguments for removing a line from a stock count (generated). */
export type RemoveCountLineArgs = GeneratedRemoveCountLineArgs;

/** Arguments for completing a stock count. The actor is session-derived (generated). */
export type CompleteStockCountArgs = GeneratedCompleteStockCountArgs;

/** Create a stock count in the store resolved from the session token. */
export const createStockCount = (
  sessionToken: string,
  args: CreateStockCountArgs,
): Promise<StockCountDto> =>
  commands.createStockCountScoped(sessionToken, args) as Promise<StockCountDto>;

/** Get a stock count from the store resolved from the session token. */
export const getStockCount = (
  sessionToken: string,
  id: string,
): Promise<StockCountDto | null> =>
  commands.getStockCountScoped(sessionToken, id) as Promise<StockCountDto | null>;

/** List stock counts from the store resolved from the session token. */
export const listStockCounts = (sessionToken: string): Promise<StockCountDto[]> =>
  commands.listStockCountsScoped(sessionToken) as Promise<StockCountDto[]>;

/** Get count lines from the store resolved from the session token. */
export const getCountLines = (
  sessionToken: string,
  countId: string,
): Promise<StockCountLineDto[]> => commands.getCountLinesScoped(sessionToken, countId);

/** Add a line to a count in the store resolved from the session token. */
export const addCountLine = (
  sessionToken: string,
  args: AddCountLineArgs,
): Promise<StockCountLineDto> => commands.addCountLineScoped(sessionToken, args);

/** Update a count line in the store resolved from the session token. */
export const updateCountLine = (
  sessionToken: string,
  args: UpdateCountLineArgs,
): Promise<void> => commands.updateCountLineScoped(sessionToken, args).then(() => undefined);

/** Remove a count line in the store resolved from the session token. */
export const removeCountLine = (
  sessionToken: string,
  args: RemoveCountLineArgs,
): Promise<void> => commands.removeCountLineScoped(sessionToken, args).then(() => undefined);

/** Complete a count in the store resolved from the session token. */
export const completeStockCount = (
  sessionToken: string,
  args: CompleteStockCountArgs,
): Promise<StockAdjustmentDto[]> => commands.completeStockCountScoped(sessionToken, args);

/** Update a count lifecycle status in the store resolved from the session token. */
export const updateStockCountStatus = (
  sessionToken: string,
  id: string,
  status: string,
): Promise<void> =>
  commands.updateStockCountStatusScoped(sessionToken, id, status).then(() => undefined);

/** List adjustments from the store resolved from the session token. */
export const listStockAdjustments = (
  sessionToken: string,
): Promise<StockAdjustmentDto[]> => commands.listStockAdjustmentsScoped(sessionToken);
