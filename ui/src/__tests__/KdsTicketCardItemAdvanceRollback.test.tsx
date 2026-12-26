/**
 * A per-item status advance on a KDS ticket is written OPTIMISTICALLY: the row moves to
 * the next status the moment the cook taps it. Before this fix it stayed there whether or
 * not the write landed, because the card called `onAdvanceItem(item)` and never learned
 * the outcome — both screens catch the rejection internally and report it in a banner.
 *
 * The ticket-level advance beside it is coherent: KdsScreen wraps it in wrapUpdate, which
 * queues the action and projects it durably (ui/src/hooks/useKdsOffline.ts, OFF-03). The
 * ITEM-level queue has no action type at all, so the only honest local response to a
 * failed item write is to put the row back and let the cook tap again. Two harms follow
 * from the old shape, and the cases below pin both:
 *
 *   1. the dot said "Served" over a write that never happened (a board poll does not
 *      repair it either — the lines refetch only on items_summary/fetchKey changes, and a
 *      failed item write changes neither), and
 *   2. the retry was consumed: nextKdsStatus('served') is null, so the second tap did
 *      nothing at all.
 */
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { KdsTicketCard } from '@/features/kds/components/KdsTicketCard';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import type { KdsOrder, KdsLineItem } from '@/api/kds';

const mockGetKdsOrderLines = vi.fn();

vi.mock('@/api/kds', () => ({
  getKdsOrderLinesScoped: (_token: string, _orderId: string) => mockGetKdsOrderLines(),
}));

vi.mock('@/features/kds/hooks/useTicketSla', () => ({
  useTicketSla: () => ({ level: 'green', display: '0s', elapsedSeconds: 0 }),
}));

vi.mock('@/components/useSound', () => ({
  useSound: () => ({ playAlert: vi.fn() }),
}));

const order: KdsOrder = {
  id: 'order-1',
  sale_id: 'sale-1',
  store_id: null,
  target_instance_id: null,
  status: 'preparing',
  items_summary: '1x Nasi Goreng',
  item_count: 1,
  display_number: 42,
  ticket_prefix: '',
  received_at: new Date(Date.now() - 60_000).toISOString(),
  started_at: null,
  ready_at: null,
  served_at: null,
  prep_time_seconds: 0,
  kitchen_zone: null,
  notes: '',
  table_number: null,
  priority: false,
};

/** One dish, already plated: the next status on the ladder is 'served'. */
const lineItem: KdsLineItem = {
  id: 'li-1',
  kds_order_id: 'order-1',
  sku: 'SKU-001',
  display_name: 'Nasi Goreng',
  qty: 1,
  course: 'main',
  modifiers: [],
  line_position: 0,
  item_status: 'ready',
  started_at: null,
  ready_at: null,
  served_at: null,
  created_at: new Date().toISOString(),
};

const ROW = '[data-testid="kds-order-card-42-item-li-1"]';

function row(): HTMLElement {
  const el = document.querySelector(ROW);
  if (!el) throw new Error('the line item row was not rendered');
  return el as HTMLElement;
}

function statusLabel(): string | null {
  return row().querySelector('.kds-ticket-item-status-label')?.textContent ?? null;
}

type Handler = (item: KdsLineItem) => Promise<boolean | void> | boolean | void;

async function renderCard(onAdvanceItem: Handler) {
  mockGetKdsOrderLines.mockResolvedValue([lineItem]);
  renderWithFluentSync(
    <KdsTicketCard
      order={order}
      onAdvance={vi.fn()}
      onAdvanceItem={onAdvanceItem}
      sessionToken="test-token"
    />,
    sharedFtl,
    kdsFtl,
  );
  await waitFor(() => expect(document.querySelector(ROW)).not.toBeNull());
}

/** The row's own 200 ms cooldown guard means a retry has to wait it out. */
async function tapRowAndSettle() {
  fireEvent.click(row());
  await waitFor(() => expect(statusLabel()).not.toBe('Preparing'));
}

describe('KdsTicketCard — a failed item advance must not leave the dish looking served', () => {
  it('puts the dish back when the write reports failure', async () => {
    await renderCard(() => Promise.resolve(false));
    expect(statusLabel()).toBe('Ready');

    await tapRowAndSettle();

    await waitFor(() => expect(statusLabel()).toBe('Ready'));
    // The stamp is the other half of the optimistic patch: served_at was invented locally
    // too, so a reverted row must not keep a served-duration badge it never earned.
    expect(row().querySelector('.kds-item-done-time')).toBeNull();
  });

  it('puts the dish back when the write throws', async () => {
    await renderCard(() => Promise.reject(new Error('session expired')));
    expect(statusLabel()).toBe('Ready');

    await tapRowAndSettle();

    await waitFor(() => expect(statusLabel()).toBe('Ready'));
  });

  it('leaves the dish advanced when the write lands', async () => {
    await renderCard(() => Promise.resolve(true));

    fireEvent.click(row());

    // The optimistic patch is deliberate: the kitchen cannot wait a round trip to see its
    // own tap. Only a FAILED write reverts.
    await waitFor(() => expect(statusLabel()).toBe('Served'));
  });

  it('lets the cook tap the dish again after a failed write', async () => {
    const handler = vi.fn().mockResolvedValueOnce(false).mockResolvedValue(true);
    await renderCard(handler);

    await tapRowAndSettle();
    await waitFor(() => expect(statusLabel()).toBe('Ready'));

    // The cooldown wrapper swallows anything inside 200 ms, so wait it out the way a cook
    // would: the point is that the row is tappable again at all. Pre-fix the row sat on
    // 'served', where canAdvanceItem is false and the tap reported nothing.
    await new Promise((resolve) => setTimeout(resolve, 250));
    fireEvent.click(row());

    await waitFor(() => expect(handler).toHaveBeenCalledTimes(2));
  });
});
