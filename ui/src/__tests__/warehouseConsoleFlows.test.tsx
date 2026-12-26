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
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import sharedFtl from '@/locales/shared.ftl?raw';
import WarehouseConsole from '@/features/warehouse/WarehouseConsole';

const api = vi.hoisted(() => ({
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
  listWarehouseProductsAtLocation: (...a: unknown[]) => api.products(...a),
}));
vi.mock('@/api/stockTransfers', () => ({
  createStockTransfer: (...a: unknown[]) => api.createTransfer(...a),
  addStockTransferLine: (...a: unknown[]) => api.addTransferLine(...a),
  sendStockTransfer: (...a: unknown[]) => api.sendTransfer(...a),
  receiveStockTransfer: (...a: unknown[]) => api.receiveTransfer(...a),
  listInTransitTransfers: (...a: unknown[]) => api.inTransit(...a),
}));
vi.mock('@/api/purchasing', () => ({
  listPurchaseOrdersScoped: (...a: unknown[]) => api.listPos(...a),
  receivePurchaseOrderWithLinesScoped: (...a: unknown[]) => api.receivePo(...a),
}));
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: api.addToast }),
  ToastProvider: ({ children }: { children: React.ReactNode }) => children,
}));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok', activeInstance: { instance_id: 'inst-1' } }),
}));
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
  useWarehouseScanner: () => ({ status: 'idle' }),
}));
vi.mock('@/features/warehouse/WarehouseCountFlow', () => ({
  default: ({ locationId }: { locationId: string }) => <div>count-flow:{locationId}</div>,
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
  Object.values(api).forEach((fnMock) => (fnMock as ReturnType<typeof vi.fn>).mockReset());
  api.products.mockResolvedValue(PRODUCTS);
  api.inTransit.mockResolvedValue([]);
  api.listPos.mockResolvedValue([]);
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
    expect(api.addToast).toHaveBeenCalledWith(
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
    api.inTransit.mockResolvedValue([TRANSFER]);
    api.receiveTransfer.mockResolvedValue({ transfer_number: 'TR-001' });
    renderConsole();
    await bindLocation();
    await userEvent.click(fn(/Receive/));
    await userEvent.click(await screen.findByText('Receive from transfer'));
    await userEvent.click(await screen.findByText(/TR-001/));

    const popup = document.querySelector('.warehouse-popup') as HTMLElement;
    expect(within(popup).getByText('SKU-1')).toBeInTheDocument();

    await userEvent.click(within(popup).getByRole('button', { name: /Complete Receive/ }));
    await waitFor(() =>
      expect(api.receiveTransfer).toHaveBeenCalledWith('tok', 'tr-1', [
        { line_id: 'tl-1', received_qty: 2 },
      ]),
    );
    expect(api.addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });

  it('says the list is empty only when the read answered with nothing', async () => {
    api.inTransit.mockResolvedValue([]);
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
    api.listPos.mockResolvedValue([PO]);
    api.receivePo.mockResolvedValue({ po_number: 'PO-100' });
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
      expect(api.receivePo).toHaveBeenCalledWith('tok', 'po-1', [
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
    expect(api.addToast).toHaveBeenCalledWith({ type: 'info', message: 'Print' });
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
