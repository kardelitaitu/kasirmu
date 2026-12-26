// ── Hardware: Barcode scanner, cash drawer, printer ──────────────

import { loggedInvoke } from '@/utils/logged-invoke';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { commands } from './generated/tablet';
import type { WeightReading as GeneratedWeightReading } from './generated/tablet';

// ── Cash Drawer ──────────────────────────────────────────────────

/** Arguments for opening a cash drawer. */
export interface OpenCashDrawerArgs {
  deviceId?: string;
}

/**
 * (`crates/kasirmu-bridge/src/hardware.rs`, struct `OpenCashDrawerArgs`, and its tablet twin
 * in `apps/mobile-tauri/src/commands/hardware.rs`) carries no
 * `apps/mobile-tauri/src/commands/hardware.rs:30`) carries no
 * `#[serde(rename_all)]`, so its field is `device_id`. It is also
 * `#[serde(default)] Option<String>`, which makes a camelCase `deviceId` key
 * fail *silently*: serde drops the unknown field, the option stays `None` and
 * the drawer registered as `"default"` opens instead of the requested one.
 * Omitting the key when unset keeps the empty-args payload shape.
 */
const cashDrawerWireArgs = (args: OpenCashDrawerArgs): { device_id?: string } =>
  args.deviceId === undefined ? {} : { device_id: args.deviceId };

/** Result of attempting to open a cash drawer. */
export interface OpenCashDrawerResult {
  opened: boolean;
}

// ── Receipt Printing (raw) ───────────────────────────────────────

/** Arguments for printing a raw receipt. */
export interface PrintReceiptArgs {
  body: string;
}

/** Result of printing a raw receipt. */
export interface PrintReceiptResult {
  printedLines: number;
}

/**
 * Arguments for printing a structured sales receipt.
 * @deprecated Prefer using `printSalesReceiptScoped` in multi-store deployments.
 */
export interface PrintSalesReceiptArgs {
  date: string;
  receiptNumber: string;
  items: {
    name: string;
    quantity: number;
    unitPrice: { minorUnits: number; currency: string };
    totalPrice: { minorUnits: number; currency: string };
    taxAmount?: { minorUnits: number; currency: string } | null;
  }[];
  subtotal: { minorUnits: number; currency: string };
  /** Discount granted on the sale, recovered by subtraction from the discounted
   *  subtotal. Printed as a negative line between SUBTOTAL and TAX
   *  (`RECEIPT-PAPER-DISCOUNT-FIELD-ABSENT-01`). */
  discount?: { minorUnits: number; currency: string } | null;
  /** Service charge added on top of the discounted, taxed amount. */
  serviceCharge?: { minorUnits: number; currency: string } | null;
  /** Tip added on top of the discounted, taxed amount. */
  tip?: { minorUnits: number; currency: string } | null;
  tax?: { minorUnits: number; currency: string } | null;
  total: { minorUnits: number; currency: string };
  payments: {
    method: string;
    amount: { minorUnits: number; currency: string };
    change?: { minorUnits: number; currency: string } | null;
    reference?: string | null | undefined;
    cardLastFour?: string | null | undefined;
  }[];
  tableNumber?: string | null;
  /** Phase 6: optional 17-digit DJP Faktur Pajak string. */
  fakturPajak?: string | null | undefined;
  storeName?: string | undefined;
  taxId?: string | null | undefined;
  taxIdLabel?: string | null | undefined;
  taxRegime?: string | null | undefined;
  documentKind?: 'receipt' | 'invoice' | 'kitchen' | 'kot' | 'bar' | undefined;
  isInvoice?: boolean | undefined;
  statutoryNumber?: string | null | undefined;
  customerName?: string | null | undefined;
  customerPhone?: string | null | undefined;
  dueDate?: string | null | undefined;
  outstandingBalance?: { minorUnits: number; currency: string } | null | undefined;
  customerTaxId?: string | null | undefined;
  /** ADR-74 D2 interim: localized stamp printed on every reprint copy
   *  (`REPRINT` / `CETAK ULANG`). Absent on an original checkout receipt. */
  reprintStamp?: string | undefined;
  /** ADR-74 D2 interim: localized line printed INSTEAD of tender rows when
   *  the reprint cannot prove the recorded breakdown (split / pay_later /
   *  legacy null method) — `payments` is empty in that case, never one
   *  fabricated full-total row. */
  tendersUnavailableNote?: string | undefined;
  printerTarget?: string | null | undefined;
}

/** Print a structured sales receipt (scoped — ADR #7). */
export const printSalesReceiptScoped = (
  sessionToken: string,
  args: PrintSalesReceiptArgs,
): Promise<{ printed: boolean }> =>
  loggedInvoke<{ printed: boolean }>('print_sales_receipt_scoped', { sessionToken, args });

/** Arguments for printing a Kasbon / receivable settlement slip. */
export interface PrintKasbonSettlementArgs {
  date: string;
  settlementNumber: string;
  customerName: string;
  customerPhone?: string | null | undefined;
  receivableReference?: string | null | undefined;
  paymentMethod: string;
  previousBalance: { minorUnits: number; currency: string };
  amountPaid: { minorUnits: number; currency: string };
  remainingBalance: { minorUnits: number; currency: string };
  cashierName?: string | null | undefined;
  note?: string | null | undefined;
  printerTarget?: string | null | undefined;
}

/** Print a Kasbon / receivable settlement slip (scoped). */
export const printKasbonSettlementSlipScoped = (
  sessionToken: string,
  args: PrintKasbonSettlementArgs,
): Promise<{ printed: boolean }> =>
  loggedInvoke<{ printed: boolean }>('print_kasbon_settlement_slip_scoped', { sessionToken, args });

/** Arguments for printing an EDC settlement slip. */
export interface PrintEdcSettlementArgs {
  settlement: {
    success: boolean;
    batchNumber?: string | null;
    transactionCount: number;
    totalAmount?: number | null;
    currency?: string | null;
    message: string;
  };
  date: string;
}

/** Print an EDC settlement slip (scoped). */
export const printEdcSettlementSlipScoped = (
  sessionToken: string,
  args: PrintEdcSettlementArgs,
): Promise<{ printed: boolean }> =>
  loggedInvoke<{ printed: boolean }>('print_edc_settlement_slip_scoped', { sessionToken, args });

// ── Barcode Scanner ──────────────────────────────────────────────

/**
 * Error thrown by scanner-related operations when the scanner hardware
 * encounters a recoverable or unrecoverable failure.
 *
 * The `code` field identifies the specific type of failure so callers
 * can surface appropriate diagnostics or recovery prompts.
 */
export class ScannerError extends Error {
  /**
   * @param message  Human-readable description of the failure.
   * @param code     Machine-readable error code (see `ScannerError.codes`).
   * @param scannerId  Optional id of the scanner that failed.
   */
  constructor(
    message: string,
    public readonly code: string,
    public readonly scannerId?: string,
  ) {
    super(message);
    this.name = 'ScannerError';
  }

  /** Canonical error codes emitted by the scanner subsystem. */
  static codes = {
    /** Scanner was physically disconnected mid-operation. */
    DISCONNECTED: 'SCANNER_DISCONNECTED',
    /** Scanner did not respond within the expected time frame. */
    TIMEOUT: 'SCANNER_TIMEOUT',
    /** Generic hardware failure (e.g. USB error, power issue). */
    HARDWARE_FAILURE: 'SCANNER_HARDWARE_FAILURE',
    /** Scanner is already claimed by another process. */
    CONFLICT: 'SCANNER_CONFLICT',
  } as const;
}

/** Information about a connected barcode scanner. */
export interface ScannerInfo {
  id: string;
}

/** Payload delivered when a barcode is scanned. */
export interface BarcodeScannedPayload {
  code: string;
  symbology: string;
}

/** Subscribe to barcode-scanned events. Returns an unsubscribe function. */
export const onBarcodeScanned = (handler: (payload: BarcodeScannedPayload) => void): Promise<UnlistenFn> =>
  listen<BarcodeScannedPayload>('barcode:scanned', (e) => handler(e.payload));

/** Subscribe to barcode scanner error events. Returns an unsubscribe function. */
export const onBarcodeError = (handler: (error: string) => void): Promise<UnlistenFn> =>
  listen<{ error: string }>('barcode:error', (e) => handler(e.payload.error));

// ── Customer Display ──────────────────────────────────────────────

/** Arguments for showing content on a customer-facing display. */
export interface DisplayShowArgs {
  displayId: string;
  line1: string;
  line2: string;
}

/**
 * (`crates/kasirmu-bridge/src/hardware.rs`, struct `DisplayShowArgs`, and its tablet twin
 * in `apps/mobile-tauri/src/commands/hardware.rs`) carries no
 * `#[serde(rename_all)]`, so its field is `display_id` — a required
 * `String`, so a camelCase `displayId` key is a hard missing-field error on
 * both shells rather than a silent default.
 */
const displayShowWireArgs = (args: DisplayShowArgs): {
  display_id: string;
  line1: string;
  line2: string;
} => ({ display_id: args.displayId, line1: args.line1, line2: args.line2 });

// ── Weight Scale ────────────────────────────────────────────────────
//
// Specta (2026-12-26): the scale doors are generated from Rust
// (generated/tablet.ts). The unscoped `read_scale_weight` exists only
// on the tablet shell — the desktop shell never registered it, so
// this wrapper has only ever worked on tablet; the scoped door is on
// both shells with an identical signature. `list_scale_devices_scoped`
// is in the registry with no UI wrapper yet. Wire truth the hand type
// got wrong: the field is `weight_grams` (snake_case, as Rust
// serializes it), not `weightGrams`, and specta types the f64 as
// `number | null`.

/** A weight reading from a connected scale (generated). */
export type WeightReading = GeneratedWeightReading;

/** Read the current weight from the registered scale, or null if none is registered. Tablet-only door. */
export const readScaleWeight = (): Promise<WeightReading | null> => commands.readScaleWeight();

// ── Device Discovery ──────────────────────────────────────────────────

/** Categories of USB hardware devices that can be discovered. */
export type DeviceCategory = 'Scanner' | 'Printer' | 'Scale' | 'Other';

/** Information about a discovered USB hardware device. */
export interface UsbDeviceInfo {
  vid: number;
  pid: number;
  manufacturer: string;
  product: string;
  serial: string;
  interfaceNumber: number;
  endpointIn: number;
  endpointOut: number | null;
  category: DeviceCategory;
  label: string;
}

// ── Scoped variants (ADR #7) ───────────────────────────────────────

/** Open a cash drawer (scoped). */
export const openCashDrawerScoped = (sessionToken: string, args: OpenCashDrawerArgs = {}): Promise<OpenCashDrawerResult> =>
  loggedInvoke<OpenCashDrawerResult>('open_cash_drawer_scoped', { sessionToken, args: cashDrawerWireArgs(args) });

/** Print a raw text receipt (scoped). */
export const printReceiptScoped = (sessionToken: string, args: PrintReceiptArgs): Promise<PrintReceiptResult> =>
  loggedInvoke<PrintReceiptResult>('print_receipt_scoped', { sessionToken, args });

/** List all registered barcode scanners (scoped). */
export const listScannersScoped = (sessionToken: string): Promise<ScannerInfo[]> =>
  loggedInvoke<ScannerInfo[]>('list_scanners_scoped', { sessionToken });

/** Start a barcode scanner (scoped). */
export const startScannerScoped = (sessionToken: string, scannerId: string): Promise<void> =>
  loggedInvoke<void>('start_scanner_scoped', { sessionToken, scannerId });

/** Stop the active barcode scanner (scoped). */
export const stopScannerScoped = (sessionToken: string): Promise<void> =>
  loggedInvoke<void>('stop_scanner_scoped', { sessionToken });

/** List all registered customer displays (scoped). */
export const listDisplaysScoped = (sessionToken: string): Promise<string[]> =>
  loggedInvoke<string[]>('list_displays_scoped', { sessionToken });

/** Show content on a customer-facing pole display (scoped). */
export const displayShowScoped = (sessionToken: string, args: DisplayShowArgs): Promise<void> =>
  loggedInvoke<void>('display_show_scoped', { sessionToken, args: displayShowWireArgs(args) });

/** Clear a customer-facing pole display (scoped). */
export const displayClearScoped = (sessionToken: string, displayId: string): Promise<void> =>
  loggedInvoke<void>('display_clear_scoped', { sessionToken, displayId });

/** Discover all connected USB hardware devices (scoped). */
export const discoverHardwareScoped = (sessionToken: string): Promise<UsbDeviceInfo[]> =>
  loggedInvoke<UsbDeviceInfo[]>('discover_hardware_scoped', { sessionToken });

/** Read the current weight from the registered scale (scoped). */
export const readScaleWeightScoped = (sessionToken: string): Promise<WeightReading | null> =>
  commands.readScaleWeightScoped(sessionToken);
