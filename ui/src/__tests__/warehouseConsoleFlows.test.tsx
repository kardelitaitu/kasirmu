// ── WarehouseConsole: the daily-operations flows ────────────────────────
//
// The console had one behavioural test (failed pickers must not claim "none"),
// which covered the failure arms only. Everything an operator actually does was
// unguarded: scanning a barcode into the session, pick-verify in SEND mode,
// removing/clearing lines, completing a RECEIVE from an in-transit transfer,
// completing a RECEIVE against a purchase order with damaged quantities, the
// F-key paths (F1/F2/F3/F4/F5/Esc), and the read-only STOCK shell.
//
// The mocked boundary is the API layer; the session state machine
// (useWarehouseSession) and the shortcut manifest stay REAL, because the point
// of these cases is that those two agree with the screen.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import sharedFtl from '@/locales/shared.ftl?raw';
import WarehouseConsole from '@/features/warehouse/WarehouseConsole';

const apiMocks = vi.hoisted(() => ({
  products: vi.fn(),
  createTransfer: vi.fn(),
  addTransferLine: vi.fn(),
  sendTransfer: vi.fn(),
  receiveTransfer: vi.fn(),
  inTransit: vi.fn(),
  listPos: vi.fn(),
  receivePo: vi.fn(),
  addToast: vi.fn(),
}));

vi.mock('@/api/products', () => ({
  listWarehouseProductsAtLocation: (...a: unknown[]) => apiMocks.products(...a),
}));
vi.mock('@/api/stockTransfers', () => ({
  createStockTransfer: (...a: unknown[]) => apiMocks.createTransfer(...a),
  addStockTransferLine: (...a: unknown[]) => apiMocks.addTransferLine(...a),
  sendStockTransfer: (...a: unknown[]) => apiMocks.sendTransfer(...a),
  receiveStockTransfer: (...a: unknown[]) => apiMocks.receiveTransfer(...a),
  listInTransitTransfers: (...a: unknown[]) => apiMocks.inTransit(...a),
}));
vi.mock('@/api/purchasing', () => ({
  listPurchaseOrdersScoped: (...a: unknown[]) => apiMocks.listPos(...a),
  receivePurchaseOrderWithLinesScoped: (...a: unknown[]) => apiMocks.receivePo(...a),
}));
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: apiMocks.addToast }),
  ToastProvider: ({ children }: { children: React.ReactNode }) => children,
}));
// Mutable so a case can mount with no token (the guarded reads) or observe the
// tablet shell's split.
const { wsState, shellState, scannerState } = vi.hoisted(() => ({
  wsState: { token: 'tok', instanceId: 'inst-1' },
  shellState: { tablet: false },
  scannerState: { cb: null as null | { onProductFound: (p: { code: string }) => void; onProductNotFound: () => void } },
}));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsState.token, activeInstance: { instance_id: wsState.instanceId } }),
}));
vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => shellState.tablet }));
// ShiftBar (mounted in round 164) reads the auth session; the shared render
// helpers do not provide AuthProvider, and mocking useAuth is the established
// workaround in this suite.
vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({ session: null, user: null }),
}));
vi.mock('@/hooks/useFullscreen', () => ({ useFullscreen: () => ({ toggleFullscreen: vi.fn() }) }));
vi.mock('@/features/inventory/LocationPicker', () => ({
  default: ({ onChange }: { onChange: (id: string) => void }) => (
    <button type="button" onClick={() => onChange('loc-1')}>pick-location</button>
  ),
}));
vi.mock('@/features/warehouse/useWarehouseScanner', () => ({
  // Keeps the callbacks so a case can drive a hardware scan the way the real
  // hook does when a barcode reader fires.
  useWarehouseScanner: (cb: typeof scannerState.cb) => {
    scannerState.cb = cb;
    return { status: 'idle' };
  },
}));
vi.mock('@/features/warehouse/WarehouseCountFlow', () => ({
  default: ({ locationId, onCompleted }: { locationId: string; onCompleted?: () => void }) => (
    <div>
      count-flow:{locationId}
      {onCompleted && <button type="button" onClick={onCompleted}>count-complete</button>}
    </div>
  ),
}));

const PRODUCTS = [
  { sku: 'SKU-1', name: 'Kopi Arabika', barcode: '8990001', rack_location: 'A1' },
  { sku: 'SKU-2', name: 'Teh Melati', barcode: '8990002', rack_location: null },
];

function l10n() {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(sharedFtl));
  return new ReactLocalization([bundle]);
}

const renderConsole = () =>
  render(
    <LocalizationProvider l10n={l10n()}>
      <WarehouseConsole />
    </LocalizationProvider>,
  );

const toolbar = () => screen.getByRole('toolbar');
// ShiftBar (mounted above the console body) also renders a text input, so the
// console's own scan field is addressed by its class rather than by role.
const scanInput = () => document.querySelector<HTMLInputElement>('.warehouse-scan-input')!;
// The product grid also renders SKUs, so session assertions read the session
// panel rather than the whole document.
const sessionText = () => document.querySelector('.warehouse-session-lines')?.textContent ?? '';
const fn = (name: RegExp) => within(toolbar()).getByRole('button', { name });

async function bindLocation() {
  await userEvent.click(await screen.findByText('pick-location'));
}

beforeEach(() => {
  wsState.token = 'tok';
  wsState.instanceId = 'inst-1';
  shellState.tablet = false;
  scannerState.cb = null;
  Object.values(apiMocks).forEach((fnMock) => (fnMock as ReturnType<typeof vi.fn>).mockReset());
  apiMocks.products.mockResolvedValue(PRODUCTS);
  apiMocks.inTransit.mockResolvedValue([]);
  apiMocks.listPos.mockResolvedValue([]);
});

describe('WarehouseConsole scan → session', () => {
  it('adds a line by barcode, clears the input and renders the line', async () => {
    renderConsole();
    await bindLocation();
    const scan = scanInput();
    await userEvent.type(scan, '8990001{Enter}');
    expect(scan).toHaveValue('');
    expect(sessionText()).toContain('SKU-1');
    expect(sessionText()).toContain('Kopi Arabika');
    // The bin is shown from the product's rack location.
    expect(sessionText()).toMatch(/A1/);
  });

  it('falls back to an exact SKU match when the code is not a barcode', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.type(scanInput(), 'SKU-2{Enter}');
    expect(sessionText()).toContain('Teh Melati');
  });

  it('warns instead of adding nothing observable when no product matches', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.type(scanInput(), '000000{Enter}');
    expect(apiMocks.addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'warning', message: expect.stringMatching(/matches that barcode/i) }),
    );
    expect(sessionText()).not.toContain('SKU-1');
  });

  it('removes a line and clears the whole session', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.type(scanInput(), '8990001{Enter}');
    await userEvent.type(scanInput(), '8990002{Enter}');
    expect(sessionText()).toContain('SKU-1');
    await userEvent.click(screen.getByRole('button', { name: 'Remove SKU-1' }));
    expect(sessionText()).not.toContain('SKU-1');
    expect(sessionText()).toContain('SKU-2');
    await userEvent.click(screen.getByRole('button', { name: /^Clear$/ }));
    expect(sessionText()).not.toContain('SKU-2');
    // Removal and clearing both return the panel to its empty sentence.
    expect(sessionText().trim()).not.toBe('');
  });
});

describe('WarehouseConsole SEND pick-verify', () => {
  it('counts a scan as a pick in SEND mode and disables Complete Send until fully picked', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Send/));
    await userEvent.type(scanInput(), '8990001{Enter}');
    // One scan = one picked unit of one unit required.
    expect(sessionText()).toMatch(/1\/1/);
    // The transfer is created through the SEND path, which also needs a
    // destination; with none set every Complete Send stays disabled rather than
    // sending nowhere. The popup and the session footer each render one.
    const complete = screen.getAllByRole('button', { name: /Complete Send/ });
    expect(complete.length).toBeGreaterThan(0);
    complete.forEach((b) => expect(b).toBeDisabled());
  });
});

describe('WarehouseConsole RECEIVE from a transfer', () => {
  const TRANSFER = {
    transfer: { id: 'tr-1', transfer_number: 'TR-001', source_location: 'Main' },
    lines: [
      { id: 'tl-1', sku: 'SKU-1', product_name: 'Kopi Arabika', qty: 2 },
    ],
  };

  it('loads the picked transfer into the session and completes the receive', async () => {
    apiMocks.inTransit.mockResolvedValue([TRANSFER]);
    apiMocks.receiveTransfer.mockResolvedValue({ transfer_number: 'TR-001' });
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from transfer'));
    await userEvent.click(await screen.findByText(/TR-001/));

    const popup = document.querySelector('.warehouse-popup') as HTMLElement;
    expect(within(popup).getByText('SKU-1')).toBeInTheDocument();

    await userEvent.click(within(popup).getByRole('button', { name: /Complete Receive/ }));
    await waitFor(() =>
      expect(apiMocks.receiveTransfer).toHaveBeenCalledWith('tok', 'tr-1', [
        { line_id: 'tl-1', received_qty: 2 },
      ]),
    );
    expect(apiMocks.addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });

  it('says the list is empty only when the read answered with nothing', async () => {
    apiMocks.inTransit.mockResolvedValue([]);
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from transfer'));
    expect(await screen.findByText('No in-transit transfers')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

describe('WarehouseConsole RECEIVE against a purchase order', () => {
  const PO = {
    id: 'po-1',
    po_number: 'PO-100',
    supplier_name: 'Pemasok',
    status: 'approved',
    lines: [{ id: 'pol-1', sku: 'SKU-2', product_name: 'Teh Melati', qty: 5 }],
  };

  it('subtracts the damaged quantity from the received quantity', async () => {
    apiMocks.listPos.mockResolvedValue([PO]);
    apiMocks.receivePo.mockResolvedValue({ po_number: 'PO-100' });
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from purchase order'));
    await userEvent.click(await screen.findByText(/PO-100/));

    const popup = document.querySelector('.warehouse-popup') as HTMLElement;
    const damaged = within(popup).getByLabelText('Damaged SKU-2');
    await userEvent.clear(damaged);
    await userEvent.type(damaged, '2');
    await userEvent.click(within(popup).getByRole('button', { name: /Complete Receive/ }));

    await waitFor(() =>
      expect(apiMocks.receivePo).toHaveBeenCalledWith('tok', 'po-1', [
        { line_id: 'pol-1', received_qty: 3, damaged_qty: 2 },
      ]),
    );
  });
});

describe('WarehouseConsole F-keys and modes', () => {
  it('switches to the STOCK shell with F4 and hides the scan row there', async () => {
    renderConsole();
    await bindLocation();
    // The scan input is autofocused on mount and every F-key carries an
    // editableGuard, so the operator must be outside an editable first.
    await userEvent.click(screen.getByRole('heading', { name: /Warehouse Inventory/i }));
    await userEvent.keyboard('{F4}');
    expect(screen.getByText(/Phase 1 shell/)).toBeInTheDocument();
    expect(document.querySelector('.warehouse-scan-input')).toBeNull();
  });

  it('opens the COUNT flow with F3', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(screen.getByRole('heading', { name: /Warehouse Inventory/i }));
    await userEvent.keyboard('{F3}');
    expect(screen.getByText('count-flow:loc-1')).toBeInTheDocument();
  });

  it('toggles the receive popup with F1 and closes it with Escape', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(screen.getByRole('heading', { name: /Warehouse Inventory/i }));
    await userEvent.keyboard('{F1}');
    expect(await screen.findByText('Receive from transfer')).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByText('Receive from transfer')).toBeNull());
  });

  it('routes F5 to the same print action the FnBar button uses', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(screen.getByRole('heading', { name: /Warehouse Inventory/i }));
    await userEvent.keyboard('{F5}');
    expect(apiMocks.addToast).toHaveBeenCalledWith({ type: 'info', message: 'Print' });
  });

  it('suppresses the guarded F-keys while the operator is typing a scan', async () => {
    renderConsole();
    await bindLocation();
    // Focus really is in the scan field -- clicking the location picker moved
    // focus away from it, so the field is focused explicitly, and without a blur
    // the editableGuard must swallow F1.
    scanInput().focus();
    await userEvent.keyboard('{F1}');
    expect(screen.queryByText('Receive from transfer')).toBeNull();
  });
});


// ── Coverage ceiling, measured (2026-12-26) ──────────────────────────
// WarehouseConsole.tsx is at 235/250 statements, 74/76 functions and 136/153
// branches over this file plus the three sibling warehouse suites. What is
// left cannot be reached from the UI:
//   :239-271  the whole completeSend body — the SEND destination dialog is
//             still a Phase 1 shell with no picker, so
//             session.destinationLocationId can never be set (product gap).
//   :277      completeReceive's early return — the Complete button that calls
//   :430      it only renders with a transfer / purchase order attached, and
//             completeReceivePo's twin is gated the same way.
//   :368      the keydown switch's default arm — every action the manifest
//             declares has its own case (the shortcut parity suites assert
//             the two sets are equal).
// ─────────────────────────────────────────────────────────────────────
// ── The console's chrome: grid, popups, picker dialogs, shell split ──────
// The flows above drive the happy paths; these cover the controls that sit
// between them (product cards, the send popup's destination, both picker
// dialogs' own buttons) and the two shell-level states: the tablet has no
// per-location stock read and no COUNT mode.
describe('WarehouseConsole chrome: grid, popups, dialogs, shell split', () => {
  const TRANSFER = {
    transfer: { id: 'tr-1', transfer_number: 'TR-001', source_location: 'Main' },
    lines: [{ id: 'tl-1', sku: 'SKU-1', product_name: 'Kopi Arabika', qty: 2 }],
  };
  const PO = {
    id: 'po-1',
    po_number: 'PO-100',
    supplier_name: 'Pemasok',
    status: 'approved',
    lines: [{ id: 'pol-1', sku: 'SKU-2', product_name: 'Teh Melati', qty: 5 }],
  };

  const sessionPanel = () => document.querySelector('.warehouse-session-panel') as HTMLElement;

  it('adds a product by clicking its card in the grid', async () => {
    renderConsole();
    await bindLocation();
    const grid = await waitFor(() => {
      const el = document.querySelector('.warehouse-grid');
      expect(el).toBeTruthy();
      return el as HTMLElement;
    });
    await userEvent.click(within(grid).getByRole('button', { name: /Kopi Arabika/ }));
    expect(sessionText()).toContain('SKU-1');
    // The card's bin label travels into the session line. Fluent wraps the
    // interpolated bin in bidi isolation marks, so the name is not contiguous.
    const bin = within(sessionPanel()).getByText(/Bin:/);
    expect(bin.textContent).toMatch(/A1/);
  });

  it('counts a pick from the SEND session row', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Send/));
    const grid = await waitFor(() => document.querySelector('.warehouse-grid') as HTMLElement);
    // A grid click adds WITHOUT picking: only a scan auto-picks in SEND.
    await userEvent.click(within(grid).getByRole('button', { name: /Kopi Arabika/ }));
    expect(sessionText()).toMatch(/0\/1/);

    await userEvent.click(within(sessionPanel()).getByRole('button', { name: /Picked: 0\/1/ }));
    expect(sessionText()).toMatch(/1\/1/);
    // Picking past the required quantity clamps instead of over-counting.
    await userEvent.click(within(sessionPanel()).getByRole('button', { name: /Picked: 1\/1/ }));
    expect(sessionText()).toMatch(/1\/1/);
  });

  it('switches to SEND with F2 and toggles its popup', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(screen.getByRole('heading', { name: /Warehouse Inventory/i }));
    await userEvent.keyboard('{F2}');
    expect(await screen.findByText('Outgoing session')).toBeInTheDocument();
    await userEvent.keyboard('{F2}');
    await waitFor(() => expect(screen.queryByText('Outgoing session')).toBeNull());

    // The popup's own Close button is the third way out (the key and the
    // destination dialog's confirm being the others).
    await userEvent.click(fn(/Send/));
    const popup = await waitFor(() => document.querySelector('.warehouse-popup') as HTMLElement);
    await userEvent.click(within(popup).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(document.querySelector('.warehouse-popup')).toBeNull());
  });

  it('answers the print and shortcut-list keys with their own actions', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(screen.getByRole('heading', { name: /Warehouse Inventory/i }));

    await userEvent.keyboard('{F5}');
    expect(apiMocks.addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'info', message: 'Print' }));

    await userEvent.keyboard('?');
    expect(apiMocks.addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'info', message: '?' }));
  });

  it('reports a failed in-transit read without claiming there is nothing', async () => {
    apiMocks.inTransit.mockRejectedValue(new Error('boom'));
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from transfer'));

    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load the list — close and try again');
    expect(screen.queryByText('No in-transit transfers')).toBeNull();
  });

  it('moves between COUNT and STOCK from the function bar', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Count/));
    expect(screen.getByText('count-flow:loc-1')).toBeInTheDocument();
    await userEvent.click(fn(/Stock/));
    expect(screen.getByText(/Phase 1 shell/)).toBeInTheDocument();
  });

  it('re-reads the inventory when a count completes', async () => {
    renderConsole();
    await bindLocation();
    await waitFor(() => expect(apiMocks.products).toHaveBeenCalledTimes(1));
    await userEvent.click(fn(/Count/));
    await userEvent.click(screen.getByRole('button', { name: 'count-complete' }));
    await waitFor(() => expect(apiMocks.products).toHaveBeenCalledTimes(2));
  });

  it('closes the receive popup from its own Close button', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    const popup = await waitFor(() => document.querySelector('.warehouse-popup') as HTMLElement);
    await userEvent.click(within(popup).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(document.querySelector('.warehouse-popup')).toBeNull());
  });

  it('opens the destination dialog from the send popup and closes it both ways', async () => {
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Send/));
    await userEvent.click(await screen.findByText('Send to…'));

    // The dialog is still the Phase 1 shell: it says so and closes.
    expect(await screen.findByText(/Phase 1 shell/)).toBeInTheDocument();
    await userEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(screen.queryByText(/Phase 1 shell/)).toBeNull());

    await userEvent.click(screen.getByText('Send to…'));
    await userEvent.click(await screen.findByTestId('confirm-dialog-cancel'));
    await waitFor(() => expect(screen.queryByText(/Phase 1 shell/)).toBeNull());
  });

  it('closes the transfer picker from both of its buttons', async () => {
    apiMocks.inTransit.mockResolvedValue([TRANSFER]);
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));

    await userEvent.click(await screen.findByText('Receive from transfer'));
    expect(await screen.findByText(/TR-001/)).toBeInTheDocument();
    await userEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(screen.queryByText(/TR-001/)).toBeNull());

    await userEvent.click(screen.getByText('Receive from transfer'));
    await userEvent.click(await screen.findByTestId('confirm-dialog-cancel'));
    await waitFor(() => expect(screen.queryByText(/TR-001/)).toBeNull());
  });

  it('closes the purchase-order picker from both of its buttons', async () => {
    apiMocks.listPos.mockResolvedValue([PO]);
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));

    await userEvent.click(await screen.findByText('Receive from purchase order'));
    expect(await screen.findByText(/PO-100/)).toBeInTheDocument();
    await userEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(screen.queryByText(/PO-100/)).toBeNull());

    await userEvent.click(screen.getByText('Receive from purchase order'));
    await userEvent.click(await screen.findByTestId('confirm-dialog-cancel'));
    await waitFor(() => expect(screen.queryByText(/PO-100/)).toBeNull());
  });

  it('takes a hardware scan through both of its callbacks', async () => {
    renderConsole();
    await bindLocation();

    await act(async () => {
      scannerState.cb!.onProductFound({ code: '8990002' });
    });
    expect(sessionText()).toContain('Teh Melati');

    await act(async () => {
      scannerState.cb!.onProductNotFound();
    });
    expect(apiMocks.addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'warning', message: 'No product matches that barcode' }),
    );
  });

  it('ignores an empty scan submit', async () => {
    renderConsole();
    await bindLocation();

    await userEvent.click(screen.getByRole('button', { name: 'Add' }));

    expect(apiMocks.addToast).not.toHaveBeenCalled();
    expect(sessionText()).toContain('Session is empty');
  });

  it('reports a failed inventory read instead of an empty grid', async () => {
    apiMocks.products.mockRejectedValue(new Error('boom'));
    renderConsole();
    await bindLocation();

    expect(await screen.findByRole('alert')).toHaveTextContent('Failed to load warehouse inventory.');
  });

  it('reports a failed purchase-order list without claiming there are none', async () => {
    apiMocks.listPos.mockRejectedValue(new Error('boom'));
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from purchase order'));

    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load the list — close and try again');
    expect(screen.queryByText('No approved purchase orders')).toBeNull();
  });

  it('reports a failed receive without clearing the session', async () => {
    apiMocks.inTransit.mockResolvedValue([TRANSFER]);
    apiMocks.receiveTransfer.mockRejectedValue(new Error('boom'));
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from transfer'));
    await userEvent.click(await screen.findByText(/TR-001/));

    const popup = document.querySelector('.warehouse-popup') as HTMLElement;
    await userEvent.click(within(popup).getByRole('button', { name: /Complete Receive/ }));

    await waitFor(() => expect(apiMocks.addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'error', message: 'Failed to adjust stock.' }),
    ));
    expect(within(popup).getByText('SKU-1')).toBeInTheDocument();
  });

  it('reports a failed purchase-order receive', async () => {
    apiMocks.listPos.mockResolvedValue([PO]);
    apiMocks.receivePo.mockRejectedValue(new Error('boom'));
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from purchase order'));
    await userEvent.click(await screen.findByText(/PO-100/));

    const popup = document.querySelector('.warehouse-popup') as HTMLElement;
    await userEvent.click(within(popup).getByRole('button', { name: /Complete Receive/ }));

    await waitFor(() => expect(apiMocks.addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'error', message: 'Failed to adjust stock.' }),
    ));
  });

  it('withholds COUNT and the stock read on the tablet shell', async () => {
    shellState.tablet = true;
    renderConsole();
    await bindLocation();

    // The tab list is built from what the shell can run: COUNT is absent.
    const tabs = document.querySelector('.warehouse-mode-tabs') as HTMLElement;
    expect(tabs.textContent).not.toMatch(/Count/);
    expect(tabs.textContent).toMatch(/Stock/);

    // The per-location read is never attempted; the honest state replaces it.
    expect(await screen.findByTestId('warehouse-stock-unavailable')).toBeInTheDocument();
    expect(apiMocks.products).not.toHaveBeenCalled();
  });

  it('reads nothing when the session has no token', async () => {
    wsState.token = '';
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from transfer'));

    expect(apiMocks.products).not.toHaveBeenCalled();
    expect(apiMocks.inTransit).not.toHaveBeenCalled();
    expect(screen.getByText('No in-transit transfers')).toBeInTheDocument();

    // Same guard on the purchase-order read.
    await userEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    await userEvent.click(screen.getByText('Receive from purchase order'));
    expect(apiMocks.listPos).not.toHaveBeenCalled();
    expect(screen.getByText('No approved purchase orders')).toBeInTheDocument();
  });

  it("receives a transfer once for a double tap while the first receive is in flight", async () => {
    // Neither Complete Receive button (session footer, receive popup) has a
    // busy/disabled state and the handler had no synchronous guard, so the
    // button stayed live for the whole IPC round trip. The backend refuses
    // the replay (receive_transfer only accepts in_transit/received_partial,
    // and a full receive lands in received), so the second tap landed in
    // the catch and toasted Failed to adjust stock over a receive that had
    // succeeded -- and both taps raced session.clear().
    apiMocks.inTransit.mockResolvedValue([TRANSFER]);
    let rejectReceive: ((e: Error) => void) | undefined;
    apiMocks.receiveTransfer.mockImplementation(
      () => new Promise((_resolve, reject) => { rejectReceive = reject; }),
    );
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText("Receive from transfer"));
    await userEvent.click(await screen.findByText(/TR-001/));
    const popup = document.querySelector(".warehouse-popup") as HTMLElement;
    const complete = within(popup).getByRole("button", { name: /Complete Receive/ });

    await act(async () => {
      fireEvent.click(complete);
      fireEvent.click(complete);
    });
    expect(
      apiMocks.receiveTransfer.mock.calls.length,
      "a double tap on Complete Receive received the transfer twice; the " +
        "backend refuses the replay, so the operator gets a stock-adjust " +
        "error toast over a receive that succeeded",
    ).toBe(1);

    // The guard releases when the write settles, even on failure: the
    // session survives a refused receive and a deliberate retry must reach
    // the handler again, not be swallowed by a latched ref.
    await act(async () => { rejectReceive?.(new Error("boom")); });
    await waitFor(() => expect(apiMocks.addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: "error" }),
    ));
    apiMocks.receiveTransfer.mockResolvedValue({ transfer_number: "TR-001" });
    await userEvent.click(within(popup).getByRole("button", { name: /Complete Receive/ }));
    await waitFor(() => expect(apiMocks.receiveTransfer).toHaveBeenCalledTimes(2));
  });

  it("receives a purchase order once for a double tap while the first receive is in flight", async () => {
    // Same unguarded shape as the transfer receive above. The backend
    // refuses the replay (receive_purchase_order_with_lines only accepts an
    // approved order; the first receive moves it to received), so the
    // second tap toasted an error over stock that had already landed.
    apiMocks.listPos.mockResolvedValue([PO]);
    let releaseReceive: ((v: unknown) => void) | undefined;
    apiMocks.receivePo.mockImplementation(
      () => new Promise((resolve) => { releaseReceive = resolve; }),
    );
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText("Receive from purchase order"));
    await userEvent.click(await screen.findByText(/PO-100/));
    const popup = document.querySelector(".warehouse-popup") as HTMLElement;
    const complete = within(popup).getByRole("button", { name: /Complete Receive/ });

    await act(async () => {
      fireEvent.click(complete);
      fireEvent.click(complete);
    });
    expect(
      apiMocks.receivePo.mock.calls.length,
      "a double tap on Complete Receive received the purchase order twice; " +
        "the backend refuses the replay, so the operator gets a stock-adjust " +
        "error toast over a receive that succeeded",
    ).toBe(1);

    await act(async () => { releaseReceive?.({ po_number: "PO-100" }); });
    await waitFor(() => expect(apiMocks.addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: "success" }),
    ));
    expect(apiMocks.receivePo).toHaveBeenCalledTimes(1);
  });
});
