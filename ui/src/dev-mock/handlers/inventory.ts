/**
 * Dev-mock handlers — inventory domain.
 *
 * Stock adjustments, inventory locations, stock alerts, inventory shifts,
 * stock thresholds, stock counts and stock transfers. Extracted from
 * `tauri-api.ts` by the agent-2 work order
 * (`todo-refactor-devmock-agents-2.md`, phase 2.2); the code is moved
 * verbatim, comments included — only its location changes.
 *
 * This module is self-contained: its handlers read one seed fixture and
 * nothing else, so it needs no injected dependencies and exports a plain
 * map rather than a factory.
 *
 * The work order also names `list_stock_levels` for this phase. No such
 * command exists in the mock — the real stock surface is `adjust_stock`,
 * `get_product_stock` (catalog, phase 2.1) and the stock-count/transfer
 * commands below, which is what moved.
 */

import type { MockHandler } from '../core/mockDispatcher';
import { MOCK_INVENTORY_LOCATIONS } from '../core/mockSeedData';

interface MockStockCount {
  id: string;
  count_number: string;
  status: 'draft' | 'in_progress' | 'completed' | 'cancelled';
  count_type: 'full' | 'cyclic' | 'spot';
  notes: string;
  counted_by: string | null;
  created_at: string;
  completed_at: string | null;
  updated_at: string;
}

interface MockCountLine {
  id: string;
  count_id: string;
  sku: string;
  product_name: string;
  expected_qty: number;
  counted_qty: number | null;
  difference: number;
  notes: string;
}

interface MockStockAdjustment {
  id: string;
  count_id: string | null;
  sku: string;
  product_name: string;
  previous_qty: number;
  adjusted_qty: number;
  reason: string;
  created_by: string | null;
  created_at: string;
}

const mockStockCounts: MockStockCount[] = [];
let mockCountLines: MockCountLine[] = [];
const mockStockAdjustments: MockStockAdjustment[] = [
  {
    id: 'adj-1',
    count_id: null,
    sku: 'CPU-R7-7800X3D',
    product_name: 'AMD Ryzen 7 7800X3D',
    previous_qty: 3,
    adjusted_qty: 8,
    reason: 'restock',
    created_by: null,
    created_at: new Date().toISOString(),
  },
];

let mockCountSeq = 1;

const mockNow = () => new Date().toISOString();

function mockEditableCount(countId: string | undefined): MockStockCount {
  const count = mockStockCounts.find((c) => c.id === countId);
  if (!count) throw new Error('stock count not found');
  if (count.status !== 'draft' && count.status !== 'in_progress') {
    throw new Error('stock count is no longer editable');
  }
  return count;
}

interface MockCreateCountArgs { countType?: string; notes?: string }
interface MockAddLineArgs { countId?: string; sku?: string; productName?: string; expectedQty?: number }
interface MockUpdateLineArgs { lineId?: string; countedQty?: number | null; notes?: string }

function mockCreateStockCount(args: MockCreateCountArgs): MockStockCount {
  const seq = mockCountSeq++;
  const now = mockNow();
  const countType = args.countType;
  const count: MockStockCount = {
    id: `count-${seq}`,
    count_number: `CNT-${now.slice(0, 10).replace(/-/g, '')}-${String(seq).padStart(3, '0')}`,
    status: 'draft',
    count_type: countType === 'cyclic' || countType === 'spot' ? countType : 'full',
    notes: typeof args.notes === 'string' ? args.notes : '',
    counted_by: null,
    created_at: now,
    completed_at: null,
    updated_at: now,
  };
  mockStockCounts.push(count);
  return { ...count };
}

function mockAddCountLine(args: MockAddLineArgs): MockCountLine {
  const countId = typeof args.countId === 'string' ? args.countId : '';
  const count = mockEditableCount(countId);
  const line: MockCountLine = {
    id: `line-${Date.now()}-${mockCountLines.length}`,
    count_id: count.id,
    sku: typeof args.sku === 'string' ? args.sku : '',
    product_name: typeof args.productName === 'string' ? args.productName : '',
    expected_qty: Number(args.expectedQty ?? 0),
    counted_qty: null,
    difference: 0,
    notes: '',
  };
  mockCountLines.push(line);
  count.updated_at = mockNow();
  return { ...line };
}

function mockUpdateCountLine(args: MockUpdateLineArgs): void {
  const line = mockCountLines.find((l) => l.id === args.lineId);
  if (!line) throw new Error('stock count line not found');
  mockEditableCount(line.count_id);
  const counted = args.countedQty === null || args.countedQty === undefined ? null : Number(args.countedQty);
  line.counted_qty = counted;
  line.difference = counted === null ? 0 : counted - line.expected_qty;
  line.notes = typeof args.notes === 'string' ? args.notes : line.notes;
}

function mockRemoveCountLine(lineId: string | undefined): void {
  const line = mockCountLines.find((l) => l.id === lineId);
  if (!line) return; // idempotent delete contract, as the Rust store
  mockEditableCount(line.count_id);
  mockCountLines = mockCountLines.filter((l) => l.id !== lineId);
}

function mockUpdateStockCountStatus(id: string | undefined, status: string | undefined): void {
  const count = mockEditableCount(id);
  const allowed: Array<[MockStockCount['status'], MockStockCount['status']]> = [
    ['draft', 'draft'],
    ['draft', 'in_progress'],
    ['draft', 'cancelled'],
    ['in_progress', 'in_progress'],
    ['in_progress', 'cancelled'],
  ];
  const next = status as MockStockCount['status'] | undefined;
  if (!next || !allowed.some(([from, to]) => from === count.status && to === next)) {
    throw new Error('invalid stock count status transition');
  }
  count.status = next;
  count.updated_at = mockNow();
}

function mockCompleteStockCount(countId: string | undefined): MockStockAdjustment[] {
  const count = mockEditableCount(countId);
  const now = mockNow();
  const adjustments: MockStockAdjustment[] = [];
  for (const line of mockCountLines.filter((l) => l.count_id === count.id)) {
    // An uncounted line produces no adjustment (STOCK-COUNT-UNCOUNTED-LINE-01).
    if (line.counted_qty === null) continue;
    const adjustment: MockStockAdjustment = {
      id: `adj-${Date.now()}-${mockStockAdjustments.length}`,
      count_id: count.id,
      sku: line.sku,
      product_name: line.product_name,
      previous_qty: line.expected_qty,
      adjusted_qty: line.counted_qty,
      reason: `stock count ${count.count_number} (${line.notes})`,
      created_by: null,
      created_at: now,
    };
    mockStockAdjustments.push(adjustment);
    adjustments.push({ ...adjustment });
  }
  count.status = 'completed';
  count.completed_at = now;
  count.updated_at = now;
  return adjustments;
}

export const inventoryHandlers: Record<string, MockHandler> = {
  'adjust_stock': () => 50,
  'adjust_stock_scoped': () => 50,


  // ═══════════════════════════════════════════════════════════════
  // INVENTORY
  // ═══════════════════════════════════════════════════════════════

  'create_inventory_location': () => 'loc-new',
  'list_inventory_locations': () => MOCK_INVENTORY_LOCATIONS,
  'update_inventory_location': () => null,
  'deactivate_inventory_location': () => null,

  'set_workspace_inventory_locations': () => null,
  'get_workspace_inventory_locations': () => [],
  'get_workspace_locations_scoped': () => [],
  'invalidate_location_cache_scoped': () => null,
  'get_low_stock_alerts_at_location_scoped': () => [],
  'active_stock_alerts_scoped': () => [],
  'acknowledge_stock_alert_scoped': () => null,

  'start_inventory_shift': () => ({
    id: 'inv-shift-1', user_id: 'user-1', location_id: 'loc-1', terminal_id: null,
    started_at: new Date().toISOString(), ended_at: null, status: 'active', notes: '',
  }),
  'end_inventory_shift': () => null,
  'get_active_inventory_shift': () => null,
  'list_inventory_shifts': () => [],

  'create_inventory_transaction': () => 'txn-new',
  'list_inventory_transactions': () => [],
  'list_inventory_transactions_for_shift': () => [],
  'get_inventory_transaction': () => null,

  'set_stock_threshold': () => null,
  'get_stock_thresholds': () => [],
  'delete_stock_threshold': () => null,


  // ═══════════════════════════════════════════════════════════════
  // INVENTORY COUNTS
  // ═══════════════════════════════════════════════════════════════

  // DEV-MOCK-STOCK-COUNT-NULL-01 (round 18). StockCountsScreen / StockCountDetail /
  // StockCountForm / StockCountHistory drive the whole physical-count workflow
  // through the `_scoped` commands (`ui/src/api/inventoryCounts.ts`) and none had a
  // dev-mock handler or an unscoped base for applyScopedAliases() to mirror, so
  // every call warned "Unhandled command" and resolved null. State lives in the
  // module-level mockStockCounts / mockCountLines / mockStockAdjustments arrays read
  // by these handlers; the semantics mirror crates/kasirmu-core/src/db/stock_counts.rs
  // (editable statuses draft|in_progress, line guards with the same messages,
  // uncounted lines produce no adjustment, adjustments record count_id).
  'create_stock_count': (payload) => {
    const raw = (payload ?? {}) as { args?: Record<string, unknown> } & Record<string, unknown>;
    return mockCreateStockCount((raw?.args ?? raw) as MockCreateCountArgs);
  },
  'get_stock_count': (payload) => {
    const raw = (payload ?? {}) as { id?: string; args?: { id?: string } };
    const found = mockStockCounts.find((c) => c.id === (raw.id ?? raw.args?.id));
    return found ? { ...found } : null;
  },
  'list_stock_counts': () => mockStockCounts.map((c) => ({ ...c })),
  'get_count_lines': (payload) => {
    const raw = (payload ?? {}) as { countId?: string; args?: { countId?: string } };
    return mockCountLines.filter((l) => l.count_id === (raw.countId ?? raw.args?.countId)).map((l) => ({ ...l }));
  },
  'add_count_line': (payload) => {
    const raw = (payload ?? {}) as { args?: Record<string, unknown> } & Record<string, unknown>;
    return mockAddCountLine((raw?.args ?? raw) as MockAddLineArgs);
  },
  'update_count_line': (payload) => {
    const raw = (payload ?? {}) as { args?: Record<string, unknown> } & Record<string, unknown>;
    mockUpdateCountLine((raw?.args ?? raw) as MockUpdateLineArgs);
    return null;
  },
  'remove_count_line': (payload) => {
    const raw = (payload ?? {}) as { lineId?: string; args?: { lineId?: string } };
    mockRemoveCountLine(raw.lineId ?? raw.args?.lineId);
    return null;
  },
  'complete_stock_count': (payload) => {
    const raw = (payload ?? {}) as { countId?: string; args?: { countId?: string } };
    return mockCompleteStockCount(raw.countId ?? raw.args?.countId);
  },
  'update_stock_count_status': (payload) => {
    const raw = (payload ?? {}) as { id?: string; status?: string; args?: { id?: string; status?: string } };
    mockUpdateStockCountStatus(raw.id ?? raw.args?.id, raw.status ?? raw.args?.status);
    return null;
  },
  'list_stock_adjustments': () => mockStockAdjustments.filter((a) => a.count_id === null).map((a) => ({ ...a })),
  'list_stock_adjustments_scoped': () => mockStockAdjustments.filter((a) => a.count_id === null).map((a) => ({ ...a })),

  // ═══════════════════════════════════════════════════════════════
  // STOCK TRANSFERS
  // ═══════════════════════════════════════════════════════════════

  'create_stock_transfer_scoped': () => ({
    id: `mock-trf-${Date.now()}`,
    transfer_number: `TRF-${Date.now().toString(36).toUpperCase()}`,
    status: 'draft',
    source_location: 'Warehouse A',
    destination_location: 'Store B',
    source_terminal_id: null,
    destination_terminal_id: null,
    notes: '',
    created_by: 'admin-1',
    received_by: null,
    created_at: new Date().toISOString(),
    sent_at: null,
    received_at: null,
    updated_at: new Date().toISOString(),
  }),
  'get_stock_transfer_scoped': () => null,
  'list_stock_transfers_scoped': () => [
    { id: 'st-1', transfer_number: 'ST-001', status: 'draft', source_location: 'Warehouse A', destination_location: 'Store B', source_terminal_id: null, destination_terminal_id: null, notes: '', created_by: 'admin-1', received_by: null, created_at: new Date().toISOString(), sent_at: null, received_at: null, updated_at: new Date().toISOString() },
  ],
  'get_stock_transfer_lines_scoped': () => [],
  'add_stock_transfer_line_scoped': () => null,
  'remove_stock_transfer_line_scoped': () => null,
  'send_stock_transfer_scoped': () => null,
  'receive_stock_transfer_scoped': () => null,
  'cancel_stock_transfer_scoped': () => null,
  // In-transit transfers — a stock-transfer read, so it lives with the transfer
  // commands above (not residue). Moved verbatim from `tauri-api.ts`
  // (Phase 5.5); single-defined (git grep). `() => []` matches the sibling
  // transfer stubs — the mock models no in-transit rows, so the list is empty.
  'list_in_transit_transfers_scoped': () => [],

  // Low-stock alerts — moved verbatim from `tauri-api.ts`'s entryHandlers
  // literal (Phase 5.5): a pure self-contained fixture array, single-defined
  // (git grep; the only other match was a prose note in sync.ts), so folding it
  // into this inventory map is a pure copy. Its natural home: it reports product
  // stock-vs-threshold, the same surface as the transfer/adjust commands above.
  'get_low_stock_alerts': () => [
    { product_id: 'RAM-D4-16GB-KF', sku: 'RAM-D4-16GB-KF', name: 'Kingston Fury Beast 16GB DDR4 3200', current_qty: 3, threshold: 10, currency: 'IDR', price_minor: 450000, cost_minor: 390000 },
    { product_id: 'MB-B650-ROG', sku: 'MB-B650-ROG', name: 'ASUS ROG Strix B650-A Gaming WiFi', current_qty: 5, threshold: 10, currency: 'IDR', price_minor: 2850000, cost_minor: 2500000 },
    { product_id: 'SSD-NV2-1TB', sku: 'SSD-NV2-1TB', name: 'Kingston NV2 1TB NVMe SSD', current_qty: 4, threshold: 8, currency: 'IDR', price_minor: 950000, cost_minor: 820000 },
    { product_id: 'PSU-RM750', sku: 'PSU-RM750', name: 'Corsair RM750e 80+ Gold PSU', current_qty: 6, threshold: 10, currency: 'IDR', price_minor: 1850000, cost_minor: 1650000 },
    { product_id: 'GPU-RTX4070', sku: 'GPU-RTX4070', name: 'MSI RTX 4070 Ventus 2X', current_qty: 2, threshold: 5, currency: 'IDR', price_minor: 8900000, cost_minor: 8100000 },
    { product_id: 'CPU-7800X3D', sku: 'CPU-7800X3D', name: 'AMD Ryzen 7 7800X3D', current_qty: 8, threshold: 10, currency: 'IDR', price_minor: 5400000, cost_minor: 4900000 },
  ],
};
