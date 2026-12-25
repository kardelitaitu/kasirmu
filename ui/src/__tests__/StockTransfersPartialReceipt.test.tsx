import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import stockTransfersFtl from '@/locales/stock-transfers.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/api/stockTransfers', () => ({
  listStockTransfers: vi.fn(),
  listInTransitTransfers: vi.fn(),
  getStockTransfer: vi.fn(),
  sendStockTransfer: vi.fn(),
  cancelStockTransfer: vi.fn(),
  receiveStockTransfer: vi.fn(),
  createStockTransfer: vi.fn(),
}));

vi.mock('@/api/products', () => ({
  listProducts: vi.fn(() => Promise.resolve([])),
  listProductsScoped: vi.fn(() => Promise.resolve([])),
}));

vi.mock('@/api/terminals', () => ({
  listTerminals: vi.fn(() => Promise.resolve([])),
  listTerminalsScoped: vi.fn(() => Promise.resolve([])),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'cashier' },
  }),
}));

import StockTransfersScreen from '@/features/stock-transfers/StockTransfersScreen';
import {
  listStockTransfers,
  listInTransitTransfers,
  getStockTransfer,
  receiveStockTransfer,
} from '@/api/stockTransfers';

const mockListTransfers = listStockTransfers as ReturnType<typeof vi.fn>;
const mockListInTransit = listInTransitTransfers as ReturnType<typeof vi.fn>;
const mockGetTransfer = getStockTransfer as ReturnType<typeof vi.fn>;
const mockReceiveTransfer = receiveStockTransfer as ReturnType<typeof vi.fn>;

// A shipment that arrived in two drops: 4 of 10 units were booked on the first
// receipt, so the transfer holds the backend status `received_partial` and the
// remaining 6 units are still on the road (or in the back room).
const partialTransfer = {
  id: 'st-p',
  transfer_number: 'ST-010',
  status: 'received_partial',
  source_location: 'Warehouse A',
  destination_location: 'Storefront',
  source_terminal_id: null,
  destination_terminal_id: null,
  notes: '',
  created_by: 'user-1',
  received_by: 'user-2',
  created_at: '2026-07-01T10:00:00Z',
  sent_at: '2026-07-01T11:00:00Z',
  received_at: '2026-07-02T09:00:00Z',
  updated_at: '2026-07-02',
};

const partialDetail = {
  transfer: partialTransfer,
  lines: [
    {
      id: 'pl-1',
      transfer_id: 'st-p',
      sku: 'SKU-010',
      product_name: 'Widget',
      qty: 10,
      received_qty: 4,
    },
  ],
};

// The remainder of a two-drop shipment is a normal event, not an exception: the
// store's receive path claims a transfer whose status is in_transit OR
// received_partial (crates/kasirmu-core/src/db/stock_transfers.rs), and writes
// `received_partial` itself when the received quantities fall short. A UI that
// gate-keeps the second receipt on `in_transit` leaves the rest of the shipment
// permanently unbookable -- the transfer can be neither received again nor
// cancelled (cancel claims draft/pending/in_transit only).
describe('StockTransfersScreen -- a partially received transfer can still be received', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockListInTransit.mockResolvedValue([]);
    mockReceiveTransfer.mockResolvedValue({ ...partialTransfer, status: 'received' });
  });

  it('offers Receive on a partially received transfer', async () => {
    const user = userEvent.setup();
    mockListTransfers.mockResolvedValue([partialTransfer]);
    mockGetTransfer.mockResolvedValue(partialDetail);
    renderWithFluentSync(<StockTransfersScreen />, stockTransfersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('ST-010')).toBeInTheDocument();
    });

    await user.click(screen.getByText('ST-010'));

    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByRole('button', { name: /receive transfer/i })).toBeInTheDocument();
    });
  });

  it('offers a filter for partially received transfers', async () => {
    mockListTransfers.mockResolvedValue([]);
    renderWithFluentSync(<StockTransfersScreen />, stockTransfersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('Received (Partial)')).toBeInTheDocument();
    });
  });

  it('asks for the quantity received now, and sends the running total', async () => {
    const user = userEvent.setup();
    mockListTransfers.mockResolvedValue([partialTransfer]);
    mockGetTransfer.mockResolvedValue(partialDetail);
    renderWithFluentSync(<StockTransfersScreen />, stockTransfersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('ST-010')).toBeInTheDocument();
    });
    await user.click(screen.getByText('ST-010'));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /receive transfer/i })).toBeInTheDocument();
    });
    await user.click(screen.getByRole('button', { name: /receive transfer/i }));

    // The field means "received now": the six units still outstanding, never the
    // ten on the manifest (the payload the backend reads is cumulative, and the
    // prefill used to claim the whole line had arrived).
    const qtyInput = await screen.findByRole('spinbutton');
    expect((qtyInput as HTMLInputElement).value).toBe('6');

    await user.clear(qtyInput);
    await user.type(qtyInput, '3');
    await user.click(screen.getByRole('button', { name: /confirm receipt/i }));

    await waitFor(() => {
      expect(mockReceiveTransfer).toHaveBeenCalledTimes(1);
    });
    const [, transferId, lines] = mockReceiveTransfer.mock.calls[0]!;
    expect(transferId).toBe('st-p');
    // 4 already booked + 3 arriving now = 7 cumulative, which is what
    // receive_transfer stores. Sending 3 would be refused as a DECREASE, and
    // sending the previous default of 10 would book all ten.
    expect(lines).toEqual([{ line_id: 'pl-1', received_qty: 7 }]);
  });
});
