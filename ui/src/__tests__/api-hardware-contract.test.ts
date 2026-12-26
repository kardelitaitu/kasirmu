/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// ── IPC contract tests for hardware.ts ─────────────────────────
//
// Verifies every exported function calls loggedInvoke with the
// correct IPC command name and argument shape.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
}));

import { listen } from '@tauri-apps/api/event';

import {
  openCashDrawerScoped,
  printSalesReceiptScoped,
  listScannersScoped,
  startScannerScoped,
  stopScannerScoped,
  listDisplaysScoped,
  displayShowScoped,
  displayClearScoped,
  readScaleWeightScoped,
  discoverHardwareScoped,
  printReceiptScoped,
  printKasbonSettlementSlipScoped,
  printEdcSettlementSlipScoped,
  onBarcodeScanned,
  onBarcodeError,
  ScannerError,
} from '@/api/hardware';

describe('hardware.ts IPC contract', () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    vi.mocked(listen).mockReset();
  });

  // ── Cash Drawer ───────────────────────────────────────────

  // `OpenCashDrawerArgs` on the Rust side has no `#[serde(rename_all)]`, so the
  // wire key is `device_id`. The field is `#[serde(default)] Option<String>`,
  // so the camelCase key would NOT error — it would silently open the
  // "default" drawer. Pin input-camelCase → invoke-snake_case (tax.ts shape).
  //
  // These two cases used to sit on the unscoped `openCashDrawer` as well. That wrapper was
  // deleted on 2026-09-16 (T22) because no screen, hook or client facade imported it, and the
  // command it invoked is registered in neither shell -- so it could not have caught a real
  // regression. The pin itself stays, and it is the same code path: both wrappers call the
  // module-private `cashDrawerWireArgs`, so mapping and omission are still graded where they
  // are actually shipped.
  it('openCashDrawerScoped with deviceId → open_cash_drawer_scoped with args.device_id', async () => {
    mockInvoke.mockResolvedValue({ opened: true });
    await openCashDrawerScoped('tok', { device_id: 'drawer-1' });
    expect(mockInvoke).toHaveBeenCalledWith('open_cash_drawer_scoped', {
      sessionToken: 'tok',
      args: {
        device_id: 'drawer-1',
      },
    });
  });

  it('openCashDrawerScoped with no deviceId omits device_id (Rust defaults to "default")', async () => {
    mockInvoke.mockResolvedValue({ opened: true });
    await openCashDrawerScoped('tok', {});
    expect(mockInvoke).toHaveBeenCalledWith('open_cash_drawer_scoped', {
      sessionToken: 'tok',
      args: {},
    });
  });

  // ── Receipt Printing ──────────────────────────────────────

  it('printSalesReceiptScoped → print_sales_receipt_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue({ printed: true });
    await printSalesReceiptScoped('tok', { date: '2026-08-19', receiptNumber: 'R1', items: [], subtotal: { minorUnits: 0, currency: 'USD' }, total: { minorUnits: 0, currency: 'USD' }, payments: [] });
    expect(mockInvoke).toHaveBeenCalledWith('print_sales_receipt_scoped', { sessionToken: 'tok', args: expect.objectContaining({ receiptNumber: 'R1' }) });
  });

  // ── Barcode Scanner ───────────────────────────────────────

  // These three cases used to pin `list_scanners` / `start_scanner` / `stop_scanner` -- commands
  // registered in NEITHER shell (T21). They are the only wire-shape coverage this surface has, so
  // deleting the unscoped wrappers without moving them would have left the registered doors with
  // no test at all while an unregistered one kept three. `start_scanner`'s camelCase `scannerId`
  // key is the load-bearing half: Tauri converts the command's OUTER name and nothing else, so a
  // payload that says `scanner_id` is silently None on the Rust side (T23's `deviceId` lesson).
  it('listScannersScoped → list_scanners_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await listScannersScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_scanners_scoped', { sessionToken: 'tok' });
  });

  it('startScannerScoped → start_scanner_scoped with sessionToken + scannerId', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await startScannerScoped('tok', 'scanner-1');
    expect(mockInvoke).toHaveBeenCalledWith('start_scanner_scoped', { sessionToken: 'tok', scannerId: 'scanner-1' });
  });

  it('stopScannerScoped → stop_scanner_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await stopScannerScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('stop_scanner_scoped', { sessionToken: 'tok' });
  });

  // ── Customer Display (scoped — ADR #7) ──────────────────────

  it('listDisplaysScoped → list_displays_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await listDisplaysScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_displays_scoped', { sessionToken: 'tok' });
  });

  // `DisplayShowArgs` on the Rust side has no `#[serde(rename_all)]` either,
  // so the wire key is `display_id` — a required `String`, i.e. a hard
  // missing-field error on both shells. Pin input-camelCase → invoke-snake_case.
  it('displayShowScoped → display_show_scoped with args.display_id', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await displayShowScoped('tok', { display_id: 'd1', line1: 'Total', line2: '$10.00' });
    expect(mockInvoke).toHaveBeenCalledWith('display_show_scoped', {
      sessionToken: 'tok',
      args: {
        display_id: 'd1',
        line1: 'Total',
        line2: '$10.00',
      },
    });
  });

  it('displayClearScoped → display_clear_scoped with sessionToken + displayId', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await displayClearScoped('tok', 'd1');
    expect(mockInvoke).toHaveBeenCalledWith('display_clear_scoped', { sessionToken: 'tok', displayId: 'd1' });
  });

  // ── Weight Scale ──────────────────────────────────────────

  it('readScaleWeightScoped → read_scale_weight_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue({ weight_grams: 500, stable: true });
    await readScaleWeightScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('read_scale_weight_scoped', { sessionToken: 'tok' });
  });

  // ── Device Discovery (scoped — ADR #7) ─────────────────────

  it('discoverHardwareScoped → discover_hardware_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue([]);
    await discoverHardwareScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('discover_hardware_scoped', { sessionToken: 'tok' });
  });

  // ── Error propagation ─────────────────────────────────────

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('device not found'));
    await expect(listScannersScoped('tok')).rejects.toThrow('device not found');
  });

  // ── Remaining print doors ────────────────────────────────────
  //
  // Both take the args payload BEFORE the session token in the generated
  // signature, the opposite of printSalesReceiptScoped — a swapped pair still
  // compiles when both are objects.

  it('printReceiptScoped → print_receipt_scoped with args and sessionToken', async () => {
    const args = { lines: ['Total 10.00'] } as unknown as Parameters<typeof printReceiptScoped>[1];
    mockInvoke.mockResolvedValue({ printed_lines: 1 });
    const result = await printReceiptScoped('tok', args);
    expect(mockInvoke).toHaveBeenCalledWith('print_receipt_scoped', { args, sessionToken: 'tok' });
    expect(result).toEqual({ printed_lines: 1 });
  });

  it('printKasbonSettlementSlipScoped → print_kasbon_settlement_slip_scoped with sessionToken and args', async () => {
    const args = { customerName: 'Budi', lines: [] } as unknown as Parameters<
      typeof printKasbonSettlementSlipScoped
    >[1];
    mockInvoke.mockResolvedValue({ printed_lines: 1 });
    await printKasbonSettlementSlipScoped('tok', args);
    expect(mockInvoke).toHaveBeenCalledWith('print_kasbon_settlement_slip_scoped', {
      sessionToken: 'tok',
      args,
    });
  });

  it('printEdcSettlementSlipScoped → print_edc_settlement_slip_scoped with sessionToken and args', async () => {
    const args = { terminalId: 'edc-1', lines: [] } as unknown as Parameters<
      typeof printEdcSettlementSlipScoped
    >[1];
    mockInvoke.mockResolvedValue({ printed_lines: 0 });
    await printEdcSettlementSlipScoped('tok', args);
    expect(mockInvoke).toHaveBeenCalledWith('print_edc_settlement_slip_scoped', {
      sessionToken: 'tok',
      args,
    });
  });

  // ── Barcode events ───────────────────────────────────────────
  //
  // These two subscriptions are the scanner's only inbound path: a wrong event
  // name means a scan is simply never delivered.

  it('onBarcodeScanned subscribes to barcode:scanned and forwards the payload', async () => {
    const unlisten = vi.fn();
    vi.mocked(listen).mockResolvedValue(unlisten);
    const handler = vi.fn();

    const release = await onBarcodeScanned(handler);
    expect(listen).toHaveBeenCalledWith('barcode:scanned', expect.any(Function));

    const cb = vi.mocked(listen).mock.calls[0]![1] as unknown as (event: {
      payload: { code: string; symbology: string };
    }) => void;
    cb({ payload: { code: '8991234567890', symbology: 'EAN13' } });
    expect(handler).toHaveBeenCalledWith({ code: '8991234567890', symbology: 'EAN13' });
    expect(release).toBe(unlisten);
  });

  // ScannerError carries the machine-readable code the recovery prompts branch on,
  // so its shape is part of the contract, not an implementation detail.
  it('ScannerError carries its code and optional scanner id', () => {
    const withId = new ScannerError('scanner unplugged', ScannerError.codes.DISCONNECTED, 'scanner-1');
    expect(withId).toBeInstanceOf(Error);
    expect(withId.name).toBe('ScannerError');
    expect(withId.message).toBe('scanner unplugged');
    expect(withId.code).toBe('SCANNER_DISCONNECTED');
    expect(withId.scannerId).toBe('scanner-1');

    const withoutId = new ScannerError('timed out', ScannerError.codes.TIMEOUT);
    expect(withoutId.code).toBe('SCANNER_TIMEOUT');
    expect(withoutId.scannerId).toBeUndefined();
  });

  it('onBarcodeError subscribes to barcode:error and forwards the error string', async () => {
    const unlisten = vi.fn();
    vi.mocked(listen).mockResolvedValue(unlisten);
    const handler = vi.fn();

    const release = await onBarcodeError(handler);
    expect(listen).toHaveBeenCalledWith('barcode:error', expect.any(Function));

    const cb = vi.mocked(listen).mock.calls[0]![1] as unknown as (event: {
      payload: { error: string };
    }) => void;
    cb({ payload: { error: 'scanner busy' } });
    expect(handler).toHaveBeenCalledWith('scanner busy');
    expect(release).toBe(unlisten);
  });
});
