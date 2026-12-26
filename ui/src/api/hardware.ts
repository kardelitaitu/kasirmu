// ── Hardware: Barcode scanner, cash drawer, printer ──────────────
//
// Specta migration: the twelve hardware doors are collected on the
// desktop shell (generated/desktop.ts); the tablet registers the same
// twelve names hand-written with identical bridge DTOs, so the
// generated calls (identical invoke names and named payloads) work on
// both shells until the tablet files join the registry. The scale
// doors below stay on the tablet bindings as before. Generated calls
// route through loggedInvoke; wrapper signatures are preserved.
//
// Wire truth the hand mirrors got wrong: `OpenCashDrawerArgs` is
// `device_id` and `DisplayShowArgs` is `display_id` (snake_case, no
// serde rename in kasirmu-bridge::hardware — the old camelCase keys
// were silently dropped / hard missing-field errors, papered over by
// hand wire mappers that are now deleted); `PrintReceiptResult` is
// `printed_lines`, not `printedLines`; `UsbDeviceInfo` fields are
// snake_case (`interface_number`/`endpoint_in`/`endpoint_out`), not
// camelCase; `PrintSalesReceiptArgs` carries no `isInvoice`,
// `statutoryNumber` or `customerTaxId` (preview-only fields, kept on
// the sales.ts intersection) and its line items carry `note`.

import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type { WeightReading as GeneratedWeightReading } from './generated/tablet';
import type {
  DeviceCategory as GeneratedDeviceCategory,
  DisplayShowArgs as GeneratedDisplayShowArgs,
  OpenCashDrawerArgs_Deserialize,
  OpenCashDrawerResult as GeneratedOpenCashDrawerResult,
  PrintEdcSettlementArgs_Deserialize,
  PrintKasbonSettlementArgs_Deserialize,
  PrintReceiptArgs as GeneratedPrintReceiptArgs,
  PrintReceiptResult as GeneratedPrintReceiptResult,
  PrintSalesReceiptArgs_Deserialize,
  PrintSalesReceiptResult as GeneratedPrintSalesReceiptResult,
  ScannerInfo as GeneratedScannerInfo,
  UsbDeviceInfo_Serialize,
} from './generated/desktop';

// ── Cash Drawer ──────────────────────────────────────────────────

/** Arguments for opening a cash drawer (generated, `device_id` wire). */
export type OpenCashDrawerArgs = OpenCashDrawerArgs_Deserialize;

/** Result of attempting to open a cash drawer (generated). */
export type OpenCashDrawerResult = GeneratedOpenCashDrawerResult;

// ── Receipt Printing (raw) ───────────────────────────────────────

/** Arguments for printing a raw receipt (generated). */
export type PrintReceiptArgs = GeneratedPrintReceiptArgs;

/** Result of printing a raw receipt (generated, `printed_lines` wire). */
export type PrintReceiptResult = GeneratedPrintReceiptResult;

/** Arguments for printing a structured sales receipt (generated). */
export type PrintSalesReceiptArgs = PrintSalesReceiptArgs_Deserialize;

/** Result of printing a structured sales receipt (generated). */
export type PrintSalesReceiptResult = GeneratedPrintSalesReceiptResult;

/** Print a structured sales receipt (scoped — ADR #7). */
export const printSalesReceiptScoped = (
  sessionToken: string,
  args: PrintSalesReceiptArgs,
): Promise<PrintSalesReceiptResult> => desktopCommands.printSalesReceiptScoped(sessionToken, args);

/** Arguments for printing a Kasbon / receivable settlement slip (generated). */
export type PrintKasbonSettlementArgs = PrintKasbonSettlementArgs_Deserialize;

/** Print a Kasbon / receivable settlement slip (scoped). */
export const printKasbonSettlementSlipScoped = (
  sessionToken: string,
  args: PrintKasbonSettlementArgs,
): Promise<PrintSalesReceiptResult> =>
  desktopCommands.printKasbonSettlementSlipScoped(sessionToken, args);

/** Arguments for printing an EDC settlement slip (generated). */
export type PrintEdcSettlementArgs = PrintEdcSettlementArgs_Deserialize;

/** Print an EDC settlement slip (scoped). */
export const printEdcSettlementSlipScoped = (
  sessionToken: string,
  args: PrintEdcSettlementArgs,
): Promise<PrintSalesReceiptResult> => desktopCommands.printEdcSettlementSlipScoped(sessionToken, args);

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

/** Information about a connected barcode scanner (generated). */
export type ScannerInfo = GeneratedScannerInfo;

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

/** Arguments for showing content on a customer-facing display (generated, `display_id` wire). */
export type DisplayShowArgs = GeneratedDisplayShowArgs;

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

/** Categories of USB hardware devices that can be discovered (generated). */
export type DeviceCategory = GeneratedDeviceCategory;

/** Information about a discovered USB hardware device (generated, snake_case wire). */
export type UsbDeviceInfo = UsbDeviceInfo_Serialize;

// ── Scoped variants (ADR #7) ───────────────────────────────────────

/** Open a cash drawer (scoped). */
export const openCashDrawerScoped = (
  sessionToken: string,
  args: OpenCashDrawerArgs = {},
): Promise<OpenCashDrawerResult> => desktopCommands.openCashDrawerScoped(args, sessionToken);

/** Print a raw text receipt (scoped). */
export const printReceiptScoped = (
  sessionToken: string,
  args: PrintReceiptArgs,
): Promise<PrintReceiptResult> => desktopCommands.printReceiptScoped(args, sessionToken);

/** List all registered barcode scanners (scoped). */
export const listScannersScoped = (sessionToken: string): Promise<ScannerInfo[]> =>
  desktopCommands.listScannersScoped(sessionToken);

/** Start a barcode scanner (scoped). */
export const startScannerScoped = async (sessionToken: string, scannerId: string): Promise<void> => {
  await desktopCommands.startScannerScoped(scannerId, sessionToken);
};

/** Stop the active barcode scanner (scoped). */
export const stopScannerScoped = async (sessionToken: string): Promise<void> => {
  await desktopCommands.stopScannerScoped(sessionToken);
};

/** List all registered customer displays (scoped). */
export const listDisplaysScoped = (sessionToken: string): Promise<string[]> =>
  desktopCommands.listDisplaysScoped(sessionToken);

/** Show content on a customer-facing pole display (scoped). */
export const displayShowScoped = async (sessionToken: string, args: DisplayShowArgs): Promise<void> => {
  await desktopCommands.displayShowScoped(args, sessionToken);
};

/** Clear a customer-facing pole display (scoped). */
export const displayClearScoped = async (sessionToken: string, displayId: string): Promise<void> => {
  await desktopCommands.displayClearScoped(displayId, sessionToken);
};

/** Discover all connected USB hardware devices (scoped). */
export const discoverHardwareScoped = (sessionToken: string): Promise<UsbDeviceInfo[]> =>
  desktopCommands.discoverHardwareScoped(sessionToken);

/** Read the current weight from the registered scale (scoped). */
export const readScaleWeightScoped = (sessionToken: string): Promise<WeightReading | null> =>
  commands.readScaleWeightScoped(sessionToken);
