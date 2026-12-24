import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import stockTransfersFtl from '@/locales/stock-transfers.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

/**
 * The stock-transfers screen must print transfer instants on the STORE's wall
 * clock, like every other money-adjacent screen (EOD, refunds, customers). The
 * `sent_at`/`received_at`/`created_at` columns are the evidence an operator uses
 * to say when stock left a location, so a device-clock rendering is wrong by the
 * device's offset: on a UTC tablet in a +07:00 store, a transfer SENT at 10:00Z
 * prints 10:00 instead of 17:00 — and a 19:00Z send prints the previous day.
 *
 * The case is built so the store's clock and the DEVICE's clock cannot coincide:
 * the store offset is picked on the opposite side of the device's own offset, and
 * a guard fails the test if the two render the same hour (which would make the
 * assertion vacuous).
 */

vi.mock('@/api/stockTransfers', () => ({
  listStockTransfers: vi.fn(),
  listInTransitTransfers: vi.fn().mockResolvedValue([]),
  getStockTransfer: vi.fn(),
  sendStockTransfer: vi.fn(),
  cancelStockTransfer: vi.fn(),
  receiveStockTransfer: vi.fn(),
  createStockTransfer: vi.fn(),
}));

const { mockGetPrimaryLocationScoped } = vi.hoisted(() => ({
  mockGetPrimaryLocationScoped: vi.fn(),
}));

vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

vi.mock('@/api/products', () => ({
  listProducts: vi.fn().mockResolvedValue([]),
  listProductsScoped: vi.fn().mockResolvedValue([]),
}));

vi.mock('@/api/terminals', () => ({
  listTerminals: vi.fn().mockResolvedValue([]),
  listTerminalsScoped: vi.fn().mockResolvedValue([]),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'cashier' },
  }),
}));

import StockTransfersScreen from '@/features/stock-transfers/StockTransfersScreen';
import { listStockTransfers } from '@/api/stockTransfers';

const mockListTransfers = listStockTransfers as ReturnType<typeof vi.fn>;

/** The device's offset in hours (positive east), from the host clock. */
const deviceHours = -new Date().getTimezoneOffset() / 60;
/**
 * A store zone whose wall clock differs from the DEVICE's at this instant.
 *
 * Not merely "different from UTC": the census replays this file under a dozen
 * host zones, and the first candidate failed there. `+14:00` and Honolulu's
 * `-10:00` differ by exactly 24 h, which is the SAME wall clock — the case
 * guarded against vacuity and the zone replay tripped it. So pick the first
 * candidate whose hour difference is neither 0 nor a multiple of 24.
 */
const storeCandidates: Array<{ offset: string; hours: number }> = [
  { offset: '-10:00', hours: -10 },
  { offset: '+10:00', hours: 10 },
  { offset: '+14:00', hours: 14 },
];
const chosenStore = storeCandidates.find(
  (c) => (Math.abs(c.hours - deviceHours) % 24) !== 0,
);
if (!chosenStore) throw new Error('no store offset discriminates against the device clock');
const storeOffset = chosenStore.offset;
const storeHours = chosenStore.hours;

function storeWall(instantIso: string, hours: number): string {
  return new Date(new Date(instantIso).getTime() + hours * 3_600_000).toLocaleString('en-US', {
    timeZone: 'UTC', year: 'numeric', month: 'short', day: 'numeric',
    hour: '2-digit', minute: '2-digit',
  });
}

const sentAt = new Date(Date.now() - 2 * 3_600_000).toISOString();

const transfer = {
  id: 'st-tz', transfer_number: 'ST-TZ', status: 'in_transit',
  source_location: 'Warehouse A', destination_location: 'Storefront',
  source_terminal_id: null, destination_terminal_id: null,
  notes: '', created_by: 'user-1', received_by: null,
  created_at: sentAt, sent_at: sentAt, received_at: null,
  updated_at: sentAt,
};

describe('StockTransfersScreen date columns', () => {
  beforeEach(() => {
    mockListTransfers.mockReset().mockResolvedValue([transfer]);
    mockGetPrimaryLocationScoped.mockReset().mockResolvedValue({ id: 'loc-1', timezone: storeOffset });
  });

  it('prints a transfer instant on the store clock, not the device clock', async () => {
    // The case is only meaningful when the two clocks disagree at this hour.
    expect(
      storeWall(sentAt, storeHours),
      'store and device clocks render the same hour — the offset choice is vacuous',
    ).not.toBe(storeWall(sentAt, deviceHours));

    renderWithFluentSync(<StockTransfersScreen />, stockTransfersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('ST-TZ')).toBeInTheDocument();
    });

    const expected = storeWall(sentAt, storeHours);
    expect(document.body.textContent).toContain(expected);
  });
});
