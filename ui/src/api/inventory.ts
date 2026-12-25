// ── Inventory: locations, workspace bindings, shifts, transactions,
//    thresholds, stock alerts, pending-sale capture/void ────────────
//
// Specta (2026-12-25): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same 24 inventory commands with identical signatures). Generated
// calls route through loggedInvoke. Do not hand-mirror these DTOs
// here. Response DTOs re-export the generated `_Serialize` shape;
// argument types the `_Deserialize` shape. Fields the Rust types carry
// as plain strings (`InventoryLocation.type`, `InventoryShift.status`,
// `StockAlertEvent.status`) generate as `string` — the old hand
// unions were narrower than the wire contract.

import { commands } from './generated/tablet';
import type {
  InventoryLocation as GeneratedInventoryLocation,
  InventoryShift_Serialize,
  InventoryTransaction_Serialize,
  InventoryTransactionLine_Serialize,
  InventoryTransactionLineInput_Deserialize,
  LowStockAlert as GeneratedLowStockAlert,
  StockAlertEvent_Serialize,
  StockThreshold_Serialize,
  WorkspaceInventoryLocation as GeneratedWorkspaceInventoryLocation,
  WorkspaceLocationBinding as GeneratedWorkspaceLocationBinding,
} from './generated/tablet';

/** An inventory location where physical/logical stock is stored. */
export type InventoryLocation = GeneratedInventoryLocation;
/** A binding between a workspace instance and an inventory location. */
export type WorkspaceInventoryLocation = GeneratedWorkspaceInventoryLocation;
/** An inventory shift (staff working window at a location). */
export type InventoryShift = InventoryShift_Serialize;
/** Inventory transaction audit session header. */
export type InventoryTransaction = InventoryTransaction_Serialize;
/** Per-SKU detail line in an inventory transaction session. */
export type InventoryTransactionLine = InventoryTransactionLine_Serialize;
/** Input for adding a line to an inventory transaction. */
export type InventoryTransactionLineInput = InventoryTransactionLineInput_Deserialize;
/** A stock threshold config for a product at a location. */
export type StockThreshold = StockThreshold_Serialize;
/** A location bound to a workspace instance, with display name and flags. */
export type WorkspaceLocationBinding = GeneratedWorkspaceLocationBinding;
/** Per-location low-stock alert row. */
export type LowStockAlert = GeneratedLowStockAlert;
/** A stock alert event, enriched with product SKU/name. */
export type StockAlertEvent = StockAlertEvent_Serialize;

// ── Locations CRUD ──

export const createInventoryLocation = (
  sessionToken: string,
  name: string,
  locationType: string,
  description: string,
): Promise<string> =>
  commands.createInventoryLocation(sessionToken, name, locationType, description);

export const listInventoryLocations = (sessionToken: string): Promise<InventoryLocation[]> =>
  commands.listInventoryLocations(sessionToken);

export const updateInventoryLocation = (
  sessionToken: string,
  id: string,
  name: string,
  locationType: string,
  description: string,
): Promise<void> =>
  commands
    .updateInventoryLocation(sessionToken, id, name, locationType, description)
    .then(() => undefined);

export const deactivateInventoryLocation = (sessionToken: string, id: string): Promise<void> =>
  commands.deactivateInventoryLocation(sessionToken, id).then(() => undefined);

// ── Workspace Location Bindings ──

export const setWorkspaceInventoryLocations = (
  sessionToken: string,
  instanceId: string,
  locations: WorkspaceInventoryLocation[],
): Promise<void> =>
  commands.setWorkspaceInventoryLocations(sessionToken, instanceId, locations).then(() => undefined);

export const getWorkspaceInventoryLocations = (
  sessionToken: string,
  instanceId: string,
): Promise<WorkspaceInventoryLocation[]> =>
  commands.getWorkspaceInventoryLocations(sessionToken, instanceId);

// ── Inventory Shifts ──

export const startInventoryShift = (
  sessionToken: string,
  locationId: string,
  notes: string,
): Promise<InventoryShift> => commands.startInventoryShift(sessionToken, locationId, notes);

export const endInventoryShift = (sessionToken: string, shiftId: string): Promise<void> =>
  commands.endInventoryShift(sessionToken, shiftId).then(() => undefined);

export const getActiveInventoryShift = (sessionToken: string): Promise<InventoryShift | null> =>
  commands.getActiveInventoryShift(sessionToken);

export const listInventoryShifts = (sessionToken: string): Promise<InventoryShift[]> =>
  commands.listInventoryShifts(sessionToken);

// ── Inventory Transaction Logs ──

export const createInventoryTransaction = (
  sessionToken: string,
  typeStr: string,
  locationId: string,
  notes: string,
  lines: InventoryTransactionLineInput[],
): Promise<string> =>
  commands.createInventoryTransaction(sessionToken, typeStr, locationId, notes, lines);

export const listInventoryTransactions = (
  sessionToken: string,
): Promise<InventoryTransaction[]> => commands.listInventoryTransactions(sessionToken);

/** List inventory transactions for a specific shift (staff + location + time window). */
export const listInventoryTransactionsForShift = (
  sessionToken: string,
  locationId: string,
  since: string,
): Promise<InventoryTransaction[]> =>
  commands.listInventoryTransactionsForShift(sessionToken, locationId, since);

export const getInventoryTransaction = (
  sessionToken: string,
  id: string,
): Promise<[InventoryTransaction, InventoryTransactionLine[]] | null> =>
  commands.getInventoryTransaction(sessionToken, id);

// ── Stock Thresholds ──

export const setStockThreshold = (
  sessionToken: string,
  productId: string,
  locationId: string | null,
  threshold: number,
  enabled: boolean,
): Promise<void> =>
  commands
    .setStockThreshold(sessionToken, productId, locationId, threshold, enabled)
    .then(() => undefined);

export const getStockThresholds = (
  sessionToken: string,
  locationId: string | null,
): Promise<StockThreshold[]> => commands.getStockThresholds(sessionToken, locationId);

export const deleteStockThreshold = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteStockThreshold(sessionToken, id).then(() => undefined);

// ── Workspace Location Bindings (Unified Resolver) ──

/** ADR-19 §10: Resolve locations bound to a workspace instance. */
export const getWorkspaceLocations = (
  sessionToken: string,
  instanceId: string,
  typeKey: string,
): Promise<WorkspaceLocationBinding[]> =>
  commands.getWorkspaceLocationsScoped(sessionToken, instanceId, typeKey);

/** ADR-19 §4: Invalidate the location resolver cache. */
export const invalidateLocationCache = (sessionToken: string): Promise<void> =>
  commands.invalidateLocationCacheScoped(sessionToken).then(() => undefined);

// ── Per-Location Low Stock Alerts ──

export const getLowStockAlertsAtLocation = (
  sessionToken: string,
  locationId: string,
  defaultThreshold: number,
): Promise<LowStockAlert[]> =>
  commands.getLowStockAlertsAtLocationScoped(sessionToken, locationId, defaultThreshold);

// ── Stock Alert Events ──

export const getActiveStockAlerts = (
  sessionToken: string,
  locationId: string,
): Promise<StockAlertEvent[]> => commands.activeStockAlertsScoped(sessionToken, locationId);

export const acknowledgeStockAlert = (sessionToken: string, alertId: string): Promise<void> =>
  commands.acknowledgeStockAlertScoped(sessionToken, alertId).then(() => undefined);

// ── Pending Sale Capture / Void ──

export const finalizeSale = (sessionToken: string, saleId: string): Promise<void> =>
  commands.finalizeSale(sessionToken, saleId).then(() => undefined);

export const voidPendingSale = (sessionToken: string, saleId: string): Promise<void> =>
  commands.voidPendingSale(sessionToken, saleId).then(() => undefined);
