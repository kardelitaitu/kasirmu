// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — the tablet argument
// order matches these wrappers; the generated object-arg call is
// order-insensitive at the Tauri boundary, so the desktop shell's
// mirrored order needs no second wrapper set). Generated calls route
// through loggedInvoke. Do not hand-mirror these DTOs here. Response
// DTOs re-export the generated `_Serialize` shape; argument types the
// `_Deserialize` shape, whose optional fields admit explicit null on
// the wire (the hand interfaces admitted omission only).

import { commands } from './generated/tablet';
import type {
  CreatePurchaseOrderArgs_Deserialize,
  CreateSupplierArgs_Deserialize,
  PoLineInput as GeneratedPoLineInput,
  PurchaseOrderDto_Serialize,
  PurchaseOrderLineDto as GeneratedPurchaseOrderLineDto,
  ReceivePoLineDto,
  SupplierDto as GeneratedSupplierDto,
  UpdatePoStatusArgs as GeneratedUpdatePoStatusArgs,
  UpdateSupplierArgs_Deserialize,
} from './generated/tablet';

/** A supplier record. */
export type SupplierDto = GeneratedSupplierDto;
/** Arguments for creating a new supplier. */
export type CreateSupplierArgs = CreateSupplierArgs_Deserialize;
/** Arguments for updating an existing supplier. */
export type UpdateSupplierArgs = UpdateSupplierArgs_Deserialize;
/** A single line input for a purchase order. */
export type PoLineInput = GeneratedPoLineInput;
/** A line item within a purchase order. */
export type PurchaseOrderLineDto = GeneratedPurchaseOrderLineDto;
/** Input for receiving one PO line with damage accounting. */
export type ReceivePoLineInput = ReceivePoLineDto;
/** A full purchase order with its line items. */
export type PurchaseOrderDto = PurchaseOrderDto_Serialize;
/** Arguments for creating a new purchase order. */
export type CreatePurchaseOrderArgs = CreatePurchaseOrderArgs_Deserialize;
/** Arguments for updating a purchase order's status. */
export type UpdatePoStatusArgs = GeneratedUpdatePoStatusArgs;

// ── Supplier API (session-scoped — ADR #7) ───────────────────────────

/** List all suppliers. */
export const listSuppliers = (sessionToken: string): Promise<SupplierDto[]> =>
  commands.listSuppliersScoped(sessionToken);

/** Get a single supplier by its identifier. */
export const getSupplier = (sessionToken: string, id: string): Promise<SupplierDto | null> =>
  commands.getSupplierScoped(sessionToken, id);

/** Create a new supplier. */
export const createSupplier = (
  sessionToken: string,
  args: CreateSupplierArgs,
): Promise<SupplierDto> => commands.createSupplierScoped(sessionToken, args);

/** Update an existing supplier. */
export const updateSupplier = (
  sessionToken: string,
  args: UpdateSupplierArgs,
): Promise<SupplierDto> => commands.updateSupplierScoped(sessionToken, args);

// ── Purchase Order API (session-scoped — ADR #7) ─────────────────────

/** List all purchase orders. */
export const listPurchaseOrders = (sessionToken: string): Promise<PurchaseOrderDto[]> =>
  commands.listPurchaseOrdersScoped(sessionToken);

/** Get a single purchase order by its identifier. */
export const getPurchaseOrder = (
  sessionToken: string,
  id: string,
): Promise<PurchaseOrderDto | null> => commands.getPurchaseOrderScoped(sessionToken, id);

/** Create a new purchase order. */
export const createPurchaseOrder = (
  sessionToken: string,
  args: CreatePurchaseOrderArgs,
): Promise<PurchaseOrderDto> => commands.createPurchaseOrderScoped(sessionToken, args);

/** Update a purchase order's status (e.g. approved, received, cancelled). */
export const updatePoStatus = (
  sessionToken: string,
  args: UpdatePoStatusArgs,
): Promise<PurchaseOrderDto> => commands.updatePoStatusScoped(sessionToken, args);

/** Mark a purchase order as received and update stock quantities. */
export const receivePurchaseOrder = (
  sessionToken: string,
  id: string,
): Promise<PurchaseOrderDto> => commands.receivePurchaseOrderScoped(sessionToken, id);

// ── Scoped variants (ADR #7) ──────────────────────────────────────────
// Review F-005: the purchasing commands are registered on the desktop
// shell as *_scoped only — production screens must call the *_scoped ones.

/** List purchase orders visible to the session's store. */
export const listPurchaseOrdersScoped = (sessionToken: string): Promise<PurchaseOrderDto[]> =>
  commands.listPurchaseOrdersScoped(sessionToken);

/** Update a purchase order's status within the session's store. */
export const updatePoStatusScoped = (
  sessionToken: string,
  args: UpdatePoStatusArgs,
): Promise<PurchaseOrderDto> => commands.updatePoStatusScoped(sessionToken, args);

/** Mark a purchase order as received (whole-order) within the session's store. */
export const receivePurchaseOrderScoped = (
  sessionToken: string,
  id: string,
): Promise<PurchaseOrderDto> => commands.receivePurchaseOrderScoped(sessionToken, id);

/** Receive a purchase order with per-line quantities within the session's store. */
export const receivePurchaseOrderWithLinesScoped = (
  sessionToken: string,
  id: string,
  lines: ReceivePoLineInput[],
): Promise<PurchaseOrderDto> =>
  commands.receivePurchaseOrderWithLinesScoped(sessionToken, id, lines);
