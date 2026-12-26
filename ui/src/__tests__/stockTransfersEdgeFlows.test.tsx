import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import stockTransfersFtl from '@/locales/stock-transfers.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import inventoryFtl from '@/locales/inventory.ftl?raw';

// The session token is READ AT RENDER from the workspace context, so it has to be a
// mutable store: the no-session arms of this screen exist precisely for a mount that
// has no token, and a static mock would make them unreachable.
const state = vi.hoisted(() => ({ token: 'tok-1' }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: state.token }),
}));

vi.mock('@/api/stockTransfers', () => ({
  listStockTransfers: vi.fn(),
  listInTransitTransfers: vi.fn(),
  getStockTransfer: vi.fn(),
  sendStockTransfer: vi.fn(),
  cancelStockTransfer: vi.fn(),
  receiveStockTransfer: vi.fn(),
  createStockTransfer: vi.fn(),
}));

const { mockListProducts, mockListTerminals } = vi.hoisted(() => ({
  mockListProducts: vi.fn(),
  mockListTerminals: vi.fn(),
}));

vi.mock('@/api/products', () => ({
  listProducts: () => mockListProducts(),
  listProductsScoped: () => mockListProducts(),
}));

vi.mock('@/api/terminals', () => ({
  listTerminals: () => mockListTerminals(),
  listTerminalsScoped: () => mockListTerminals(),
}));

import StockTransfersScreen from '@/features/stock-transfers/StockTransfersScreen';
import {
  listStockTransfers,
  listInTransitTransfers,
  getStockTransfer,
  sendStockTransfer,
  cancelStockTransfer,
  receiveStockTransfer,
  createStockTransfer,
} from '@/api/stockTransfers';

const mockListTransfers = listStockTransfers as ReturnType<typeof vi.fn>;
const mockListInTransit = listInTransitTransfers as ReturnType<typeof vi.fn>;
const mockGetTransfer = getStockTransfer as ReturnType<typeof vi.fn>;
const mockSendTransfer = sendStockTransfer as ReturnType<typeof vi.fn>;
const mockCancelTransfer = cancelStockTransfer as ReturnType<typeof vi.fn>;
const mockReceiveTransfer = receiveStockTransfer as ReturnType<typeof vi.fn>;
const mockCreateTransfer = createStockTransfer as ReturnType<typeof vi.fn>;

const draft = {
  id: 'st-1', transfer_number: 'ST-001', status: 'draft',
  source_location: 'Warehouse A', destination_location: 'Storefront',
  source_terminal_id: null, destination_terminal_id: null,
  notes: '', created_by: 'user-1', received_by: null,
  created_at: '2026-07-01T10:00:00Z', sent_at: null, received_at: null,
  updated_at: '2026-07-01',
};

const inTransit = {
  id: 'st-2', transfer_number: 'ST-002', status: 'in_transit',
  source_location: 'Warehouse B', destination_location: 'Store B',
  source_terminal_id: null, destination_terminal_id: null,
  notes: 'Urgent', created_by: 'user-1', received_by: null,
  created_at: '2026-07-02T08:00:00Z', sent_at: '2026-07-02T12:00:00Z', received_at: null,
  updated_at: '2026-07-02',
};

const draftDetail = {
  transfer: draft,
  lines: [
    { id: 'line-1', transfer_id: 'st-1', sku: 'SKU-001', product_name: 'Widget', qty: 10, received_qty: 0 },
  ],
};

const transitDetail = {
  transfer: inTransit,
  lines: [
    { id: 'line-3', transfer_id: 'st-2', sku: 'SKU-003', product_name: 'Thing', qty: 8, received_qty: 0 },
  ],
};

const mount = () =>
  renderWithFluentSync(<StockTransfersScreen />, stockTransfersFtl, sharedFtl, inventoryFtl);

/** The top-most dialog: the detail overlay and a modal opened from it are both role=dialog. */
const topDialog = () => screen.getAllByRole('dialog').at(-1)!;

const openDraftDetail = async () => {
  const user = userEvent.setup();
  mockGetTransfer.mockResolvedValue(draftDetail);
  await waitFor(() => expect(screen.getByText('ST-001')).toBeInTheDocument());
  await user.click(screen.getByText('ST-001'));
  await screen.findByTestId('stock-transfer-detail-destination');
  return user;
};

describe('StockTransfersScreen — the arms a happy path never reaches', () => {
  beforeEach(() => {
    state.token = 'tok-1';
    mockListTransfers.mockReset().mockResolvedValue([draft, inTransit]);
    mockListInTransit.mockReset().mockResolvedValue([]);
    mockGetTransfer.mockReset().mockResolvedValue(draftDetail);
    mockSendTransfer.mockReset().mockResolvedValue(undefined);
    mockCancelTransfer.mockReset().mockResolvedValue(undefined);
    mockReceiveTransfer.mockReset().mockResolvedValue(undefined);
    mockCreateTransfer.mockReset().mockResolvedValue(undefined);
    mockListProducts.mockReset().mockResolvedValue([{ sku: 'SKU-9', name: 'Nine', unit: 'pcs' }]);
    mockListTerminals.mockReset().mockResolvedValue([{ id: 'term-1', name: 'Register 1' }]);
  });

  // ── No session ───────────────────────────────────────────────
  it('asks for nothing it cannot scope when the mount has no session', async () => {
    state.token = '';
    const user = userEvent.setup();
    mount();

    // The audit read is scoped: an unscoped call would be refused by the shell and
    // report a broken panel, so the read is skipped outright.
    expect(mockListInTransit).not.toHaveBeenCalled();

    // The create is the one write this screen makes without a confirm step, so a
    // tokenless mount must not even attempt it.
    await user.click(screen.getByRole('button', { name: /new transfer/i }));
    await user.type(document.querySelector('.stock-transfers-line-sku') as HTMLInputElement, 'SKU-9');
    await user.click(screen.getByRole('button', { name: /create transfer/i }));
    expect(mockCreateTransfer).not.toHaveBeenCalled();
  });

  // ── Load ─────────────────────────────────────────────────────
  it('reports a list read that throws before it can be settled', async () => {
    // listStockTransfers runs OUTSIDE settleRead's promise wrapper, so a synchronous
    // throw escapes Promise.all and lands in load()'s own catch — the one arm a
    // rejected promise never reaches.
    mockListTransfers.mockImplementation(() => {
      throw new Error('ipc exploded');
    });
    mount();
    expect(await screen.findByText('Failed to load stock transfers')).toBeInTheDocument();
  });

  it('drops a superseded detail rejection instead of blaming the opener', async () => {
    const user = userEvent.setup();
    mockListTransfers.mockResolvedValue([draft, inTransit]);

    let rejectFirst: (e: unknown) => void = () => {};
    const firstPending = new Promise((_resolve, reject) => {
      rejectFirst = reject;
    });
    mockGetTransfer.mockImplementationOnce(() => firstPending).mockResolvedValue(transitDetail);

    mount();
    await waitFor(() => expect(screen.getByText('ST-001')).toBeInTheDocument());
    await user.click(screen.getByText('ST-001'));
    await user.click(screen.getByText('ST-002'));
    await waitFor(() =>
      expect(screen.getByTestId('stock-transfer-detail-destination')).toHaveTextContent('Store B'),
    );

    await act(async () => {
      rejectFirst(new Error('store busy'));
      await firstPending.catch(() => undefined);
    });

    // The late failure belongs to a read the operator already superseded: it must not
    // raise a banner over a detail that answered, and it must not clear the spinner of
    // the read that is still in flight.
    expect(screen.queryByText('Failed to load stock transfers')).toBeNull();
    expect(screen.getByTestId('stock-transfer-detail-destination')).toHaveTextContent('Store B');
  });

  it('reports a refused send over the detail it was sent from', async () => {
    mockSendTransfer.mockRejectedValue(new Error('not draft'));
    mount();
    const user = await openDraftDetail();
    await user.click(within(topDialog()).getByRole('button', { name: /send transfer/i }));
    expect(await screen.findByText('Failed to send transfer')).toBeInTheDocument();
  });

  // ── Receive ──────────────────────────────────────────────────
  const openReceive = async () => {
    mockGetTransfer.mockResolvedValue(transitDetail);
    const user = userEvent.setup();
    mount();
    await waitFor(() => expect(screen.getByText('ST-002')).toBeInTheDocument());
    await user.click(screen.getByText('ST-002'));
    const detail = await screen.findByTestId('stock-transfer-detail-destination');
    expect(detail).toHaveTextContent('Store B');
    await user.click(within(topDialog()).getByRole('button', { name: /receive transfer/i }));
    return user;
  };

  const receiveQty = (index: number) =>
    screen.getAllByRole('dialog').at(-1)!.querySelectorAll<HTMLInputElement>('input[type="number"]')[index]!;

  it('refuses a fractional quantity and keeps the receipt open', async () => {
    const user = await openReceive();
    fireEvent.change(receiveQty(0), { target: { value: '1.5' } });
    await user.click(screen.getByRole('button', { name: /confirm receipt/i }));

    expect(await screen.findByText('Quantities must be whole numbers')).toBeInTheDocument();
    expect(mockReceiveTransfer).not.toHaveBeenCalled();
  });

  it('refuses more than the outstanding quantity and names what is left', async () => {
    const user = await openReceive();
    fireEvent.change(receiveQty(0), { target: { value: '99' } });
    await user.click(screen.getByRole('button', { name: /confirm receipt/i }));

    // The message carries the SKU and the remaining count, not a generic refusal:
    // the operator has to know WHICH line they over-typed.
    expect(await screen.findByText(/SKU-003: only 8 left to receive/)).toBeInTheDocument();
    expect(mockReceiveTransfer).not.toHaveBeenCalled();
  });

  it('reports a failed receipt inside the modal that asked for it', async () => {
    mockReceiveTransfer.mockRejectedValue(new Error('already received'));
    const user = await openReceive();
    fireEvent.change(receiveQty(0), { target: { value: '3' } });
    await user.click(screen.getByRole('button', { name: /confirm receipt/i }));

    expect(await screen.findByText('Failed to receive transfer')).toBeInTheDocument();
    // The dialog stays up: the quantities the operator typed are still there to retry.
    expect(screen.getAllByRole('dialog').at(-1)!.textContent).toContain('Confirm Receipt');
  });

  // ── Cancel / reverse ─────────────────────────────────────────
  it('closes the detail it cancelled and reports a refusal that did not', async () => {
    mount();
    const user = await openDraftDetail();
    await user.click(within(topDialog()).getByRole('button', { name: 'Cancel', hidden: false }));
    await waitFor(() => expect(mockCancelTransfer).toHaveBeenCalledWith('tok-1', 'st-1'));
    // Both lists refresh from the same fact, and the overlay closes with its transfer.
    await waitFor(() => expect(screen.queryByTestId('stock-transfer-detail-destination')).toBeNull());

    mockCancelTransfer.mockRejectedValue(new Error('not draft'));
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByText('Failed to cancel transfer')).toBeInTheDocument();
  });

  it('reverses a transfer from the audit panel, and says when it could not', async () => {
    const user = userEvent.setup();
    mockListInTransit.mockResolvedValue([{ transfer: inTransit, lines: transitDetail.lines }]);
    mount();
    await waitFor(() => expect(screen.getByTestId('transit-card-ST-002')).toBeInTheDocument());

    await user.click(within(screen.getByTestId('transit-card-ST-002')).getByRole('button', { name: /reverse transfer/i }));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(mockCancelTransfer).toHaveBeenCalledWith('tok-1', 'st-2'));

    mockCancelTransfer.mockRejectedValue(new Error('gone'));
    await user.click(within(screen.getByTestId('transit-card-ST-002')).getByRole('button', { name: /reverse transfer/i }));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));
    expect(await screen.findByText('Failed to reverse transfer')).toBeInTheDocument();
  });

  it('backs out of the reverse confirmation without writing anything', async () => {
    const user = userEvent.setup();
    mockListInTransit.mockResolvedValue([{ transfer: inTransit, lines: transitDetail.lines }]);
    mount();
    await waitFor(() => expect(screen.getByTestId('transit-card-ST-002')).toBeInTheDocument());

    await user.click(within(screen.getByTestId('transit-card-ST-002')).getByRole('button', { name: /reverse transfer/i }));
    await user.click(screen.getByTestId('confirm-dialog-cancel'));
    expect(mockCancelTransfer).not.toHaveBeenCalled();
  });

  it('opens the detail from the audit card number, not only from the table', async () => {
    const user = userEvent.setup();
    mockListInTransit.mockResolvedValue([{ transfer: inTransit, lines: transitDetail.lines }]);
    mount();
    await waitFor(() => expect(screen.getByTestId('transit-card-ST-002')).toBeInTheDocument());

    mockGetTransfer.mockResolvedValue(transitDetail);
    await user.click(within(screen.getByTestId('transit-card-ST-002')).getByRole('button', { name: 'ST-002' }));
    expect(await screen.findByTestId('stock-transfer-detail-destination')).toHaveTextContent('Store B');
    expect(mockGetTransfer).toHaveBeenCalledWith('tok-1', 'st-2');
  });

  // ── Create ───────────────────────────────────────────────────
  const openCreate = async () => {
    const user = userEvent.setup();
    mount();
    await user.click(screen.getByRole('button', { name: /new transfer/i }));
    return user;
  };

  it('wires the terminals, notes, catalogue autofill and line removal into one payload', async () => {
    const user = await openCreate();
    fireEvent.change(document.getElementById('st-source-terminal')!, { target: { value: 'term-1' } });
    fireEvent.change(document.getElementById('st-dest-terminal')!, { target: { value: 'term-1' } });
    await user.type(document.getElementById('st-notes')!, 'for the weekend');

    const sku = document.querySelectorAll<HTMLInputElement>('.stock-transfers-line-sku')[0]!;
    await user.type(sku, 'SKU-9');
    // The catalogue read names the product; the operator can still overwrite it.
    const name = document.querySelectorAll<HTMLInputElement>('.stock-transfers-line-name')[0]!;
    await waitFor(() => expect(name.value).toBe('Nine'));
    await user.clear(name);
    await user.type(name, 'Nine (damaged box)');
    fireEvent.change(document.querySelectorAll<HTMLInputElement>('.stock-transfers-line-qty')[0]!, {
      target: { value: '2' },
    });

    // A second row, then removed again: the row list follows the operator.
    await user.click(screen.getByRole('button', { name: /add line/i }));
    expect(document.querySelectorAll('.stock-transfers-line-row')).toHaveLength(2);
    await user.click(screen.getAllByRole('button', { name: 'Remove line' })[1]!);
    expect(document.querySelectorAll('.stock-transfers-line-row')).toHaveLength(1);

    await user.click(screen.getByRole('button', { name: /create transfer/i }));
    await waitFor(() =>
      expect(mockCreateTransfer).toHaveBeenCalledWith(
        'tok-1',
        null,
        null,
        'term-1',
        'term-1',
        'for the weekend',
        [
          {
            id: '',
            transfer_id: '',
            sku: 'SKU-9',
            product_name: 'Nine (damaged box)',
            qty: 2,
            received_qty: 0,
          },
        ],
      ),
    );
  });

  it('refuses a fractional line quantity before it writes anything', async () => {
    const user = await openCreate();
    await user.type(document.querySelectorAll<HTMLInputElement>('.stock-transfers-line-sku')[0]!, 'SKU-9');
    fireEvent.change(document.querySelectorAll<HTMLInputElement>('.stock-transfers-line-qty')[0]!, {
      target: { value: '2.5' },
    });
    await user.click(screen.getByRole('button', { name: /create transfer/i }));

    expect(await screen.findByText('Quantities must be whole numbers')).toBeInTheDocument();
    expect(mockCreateTransfer).not.toHaveBeenCalled();
    // The ref was released: the button is usable again rather than latched forever.
    expect(screen.getByRole('button', { name: /create transfer/i })).toBeEnabled();
  });

  it('asks for a line before it will create a transfer', async () => {
    const user = await openCreate();
    await user.click(screen.getByRole('button', { name: /create transfer/i }));
    expect(
      await screen.findByText('Add at least one line item with a quantity greater than 0.'),
    ).toBeInTheDocument();
    expect(mockCreateTransfer).not.toHaveBeenCalled();
  });

  it('reports a refused create and keeps the form open', async () => {
    mockCreateTransfer.mockRejectedValue(new Error('duplicate transfer'));
    const user = await openCreate();
    await user.type(document.querySelectorAll<HTMLInputElement>('.stock-transfers-line-sku')[0]!, 'SKU-9');
    await user.click(screen.getByRole('button', { name: /create transfer/i }));

    expect(await screen.findByText('Failed to create transfer')).toBeInTheDocument();
    expect(document.querySelectorAll('.stock-transfers-line-row')).toHaveLength(1);
  });

  // ── Undateable values ────────────────────────────────────────
  it('flags nothing it cannot date, and prints a dash for a missing instant', async () => {
    // isOverdue drives a warning badge. A missing or unparseable sent_at must NOT
    // read as "overdue", and a null created_at must print an em dash rather than
    // the string "Invalid Date".
    const undated = { ...draft, id: 'st-5', transfer_number: 'ST-005', created_at: null };
    const unparseable = { ...inTransit, id: 'st-6', transfer_number: 'ST-006', sent_at: 'not-a-date' };
    const noSent = { ...inTransit, id: 'st-7', transfer_number: 'ST-007', sent_at: null };
    mockListTransfers.mockResolvedValue([undated as unknown as typeof draft]);
    mockListInTransit.mockResolvedValue([
      { transfer: unparseable, lines: [] },
      { transfer: noSent, lines: [] },
    ]);
    mount();

    await waitFor(() => expect(screen.getByTestId('transit-card-ST-006')).toBeInTheDocument());
    expect(screen.queryByText('Over 24 h in transit')).toBeNull();
    expect(screen.getByTestId('transit-card-ST-006').className).not.toContain('--overdue');
    expect(screen.getByTestId('transit-card-ST-007').className).not.toContain('--overdue');
    // The created column of the undated row, and the sent column of both cards.
    expect(screen.getByText('ST-005').closest('tr')!.textContent).toContain('—');
  });

  it('opens the detail from the row View button as well as the number', async () => {
    const user = userEvent.setup();
    mount();
    await waitFor(() => expect(screen.getByText('ST-001')).toBeInTheDocument());

    // The number is a link button and the View control is a second door into the
    // same handler; only one of them was ever clicked.
    // Two rows, each with a View control: the first (draft) row is the one whose
    // id the handler is asserted against.
    await user.click(screen.getAllByRole('button', { name: /view/i })[0]!);
    expect(await screen.findByTestId('stock-transfer-detail-destination')).toHaveTextContent('Storefront');
    expect(mockGetTransfer).toHaveBeenCalledWith('tok-1', 'st-1');
  });
});
