import { loggedInvoke } from '@/utils/logged-invoke';

// ── Supplier types ──────────────────────────────────────────────────

/** A supplier record. */
export interface SupplierDto {
  id: string;
  code: string;
  name: string;
  contact_person: string;
  phone: string;
  email: string;
  address: string;
  tax_id: string;
  payment_terms: string;
  notes: string;
  status: string;
  created_at: string;
  updated_at: string;
}

/** Arguments for creating a new supplier. */
export interface CreateSupplierArgs {
  code: string;
  name: string;
  contact_person?: string;
  phone?: string;
  email?: string;
  address?: string;
  tax_id?: string;
  payment_terms?: string;
  notes?: string;
}

/** Arguments for updating an existing supplier. */
export interface UpdateSupplierArgs {
  id: string;
  code: string;
  name: string;
  contact_person?: string;
  phone?: string;
  email?: string;
  address?: string;
  tax_id?: string;
  payment_terms?: string;
  notes?: string;
  status?: string;
}

// ── Purchase Order types ────────────────────────────────────────────

/** A single line input for a purchase order. */
export interface PoLineInput {
  sku: string;
  product_name: string;
  qty: number;
  unit_cost_minor: number;
}

/** A line item within a purchase order. */
export interface PurchaseOrderLineDto {
  id: string;
  po_id: string;
  sku: string;
  product_name: string;
  qty: number;
  unit_cost_minor: number;
  line_total_minor: number;
  received_qty: number;
  damaged_qty: number;
}

/** Input for receiving one PO line with damage accounting. */
export interface ReceivePoLineInput {
  line_id: string;
  received_qty: number;
  damaged_qty: number;
}

/** A full purchase order with its line items. */
export interface PurchaseOrderDto {
  id: string;
  po_number: string;
  supplier_id: string;
  status: string;
  order_date: string;
  expected_date: string;
  received_date: string | null;
  subtotal_minor: number;
  tax_minor: number;
  total_minor: number;
  notes: string;
  created_by: string | null;
  created_at: string;
  updated_at: string;
  lines: PurchaseOrderLineDto[];
  supplier_name: string | null;
}

/** Arguments for creating a new purchase order. */
export interface CreatePurchaseOrderArgs {
  po_number: string;
  supplier_id: string;
  expected_date?: string;
  notes?: string;
  /** Location the receipt lands at; omit for the canonical default location. */
  location_id?: string;
  lines: PoLineInput[];
}

/** Arguments for updating a purchase order's status. */
export interface UpdatePoStatusArgs {
  id: string;
  status: string;
}

// ── Supplier API (session-scoped — ADR #7) ───────────────────────────

/** List all suppliers. */
export const listSuppliers = (sessionToken: string): Promise<SupplierDto[]> =>
  loggedInvoke<SupplierDto[]>('list_suppliers_scoped', { sessionToken });

/** Get a single supplier by its identifier. */
export const getSupplier = (sessionToken: string, id: string): Promise<SupplierDto | null> =>
  loggedInvoke<SupplierDto | null>('get_supplier_scoped', { sessionToken, id });

/** Create a new supplier. */
export const createSupplier = (sessionToken: string, args: CreateSupplierArgs): Promise<SupplierDto> =>
  loggedInvoke<SupplierDto>('create_supplier_scoped', { sessionToken, args });

/** Update an existing supplier. */
export const updateSupplier = (sessionToken: string, args: UpdateSupplierArgs): Promise<SupplierDto> =>
  loggedInvoke<SupplierDto>('update_supplier_scoped', { sessionToken, args });

// ── Purchase Order API (session-scoped — ADR #7) ─────────────────────

/** List all purchase orders. */
export const listPurchaseOrders = (sessionToken: string): Promise<PurchaseOrderDto[]> =>
  loggedInvoke<PurchaseOrderDto[]>('list_purchase_orders_scoped', { sessionToken });

/** Get a single purchase order by its identifier. */
export const getPurchaseOrder = (sessionToken: string, id: string): Promise<PurchaseOrderDto | null> =>
  loggedInvoke<PurchaseOrderDto | null>('get_purchase_order_scoped', { sessionToken, id });

/** Create a new purchase order. */
export const createPurchaseOrder = (sessionToken: string, args: CreatePurchaseOrderArgs): Promise<PurchaseOrderDto> =>
  loggedInvoke<PurchaseOrderDto>('create_purchase_order_scoped', { sessionToken, args });

/** Update a purchase order's status (e.g. approved, received, cancelled). */
export const updatePoStatus = (sessionToken: string, args: UpdatePoStatusArgs): Promise<PurchaseOrderDto> =>
  loggedInvoke<PurchaseOrderDto>('update_po_status_scoped', { sessionToken, args });

/** Mark a purchase order as received and update stock quantities. */
export const receivePurchaseOrder = (sessionToken: string, id: string): Promise<PurchaseOrderDto> =>
  loggedInvoke<PurchaseOrderDto>('receive_purchase_order_scoped', { sessionToken, id });

// ── Scoped variants (ADR #7) ──────────────────────────────────────────
// Review F-005: the purchasing commands are registered on the desktop
// shell as *_scoped only — production screens must call the *_scoped ones.

/** List purchase orders visible to the session's store. */
export const listPurchaseOrdersScoped = (sessionToken: string): Promise<PurchaseOrderDto[]> =>
  loggedInvoke<PurchaseOrderDto[]>('list_purchase_orders_scoped', { sessionToken });

/** Update a purchase order's status within the session's store. */
export const updatePoStatusScoped = (
  sessionToken: string,
  args: UpdatePoStatusArgs,
): Promise<PurchaseOrderDto> =>
  loggedInvoke<PurchaseOrderDto>('update_po_status_scoped', { args, sessionToken });

/** Mark a purchase order as received (whole-order) within the session's store. */
export const receivePurchaseOrderScoped = (
  sessionToken: string,
  id: string,
): Promise<PurchaseOrderDto> =>
  loggedInvoke<PurchaseOrderDto>('receive_purchase_order_scoped', { id, sessionToken });

/** Receive a purchase order with per-line quantities within the session's store. */
export const receivePurchaseOrderWithLinesScoped = (
  sessionToken: string,
  id: string,
  lines: ReceivePoLineInput[],
): Promise<PurchaseOrderDto> =>
  loggedInvoke<PurchaseOrderDto>('receive_purchase_order_with_lines_scoped', {
    id,
    lines,
    sessionToken,
  });
