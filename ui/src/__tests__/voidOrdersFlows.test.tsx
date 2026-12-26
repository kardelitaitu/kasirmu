/**
 * VoidOrdersScreen — the operator paths the main suite never takes.
 *
 * ui/src/__tests__/VoidOrdersScreen.test.tsx covers the list render, the status
 * chips, the detail view and the void write. What it never drives:
 *
 *   - the SEARCH field (VoidOrdersScreen.tsx:238-:245 filter, :369 onChange) —
 *     the screen's only way to find a sale whose id the operator does not know;
 *   - the row's own Void button (:547-:560 -> :552), a second entry point into
 *     the same detail view that no case had ever clicked;
 *   - the PAGER (:570-:592). PERF-07 puts every unbounded list behind
 *     LIST_PAGE_SIZE, so page 2 of a 60-sale list is only reachable by clicking;
 *   - backToList (:323-:331), the one handler that resets the whole detail
 *     state — reached by Back, Cancel and Go back, none of them exercised;
 *   - the failure arms of BOTH reads (:177 list, :206-:208 detail). A failed
 *     detail read must not claim 'Order not found.' about a sale that exists;
 *   - the 'other' reason input (:831-:846), including its trimmed payload;
 *   - the pending badge arm (:51).
 *
 * Ceilings, measured: :268 (handleVoid's !activeSaleId || !detail) and :271-:273
 * (the empty-reason refusal) sit behind a Confirm button that is `disabled` until
 * the reason is non-empty, and :175/:201 read zero on runs whose neighbouring
 * statements exceed the request count — the V8 attribution caveat recorded in the
 * campaign record (a zero is a lead, not a finding).
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/api/sales', () => ({
  listSalesScoped: vi.fn(),
  getSaleScoped: vi.fn(),
  voidSaleScoped: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'session-1' }),
}));

// The stamp is formatted in the store's zone; the screen only needs a zone here.
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => 'UTC' }));

import VoidOrdersScreen from '@/features/sales/VoidOrdersScreen';
import { listSalesScoped, getSaleScoped, voidSaleScoped } from '@/api/sales';

const mockListSalesScoped = listSalesScoped as ReturnType<typeof vi.fn>;
const mockGetSaleScoped = getSaleScoped as ReturnType<typeof vi.fn>;
const mockVoidSale = voidSaleScoped as ReturnType<typeof vi.fn>;

function sale(overrides: Record<string, unknown> = {}) {
  return {
    id: 'ORD-001',
    createdAt: '2026-07-05T10:00:00Z',
    status: 'active',
    total: { minor_units: 35000, currency: 'IDR' },
    lineCount: 3,
    paymentMethod: 'CASH',
    userId: 'user-1',
    ...overrides,
  };
}

const sampleSales = [
  sale(),
  sale({ id: 'ORD-002', createdAt: '2026-07-05T11:00:00Z', status: 'completed', paymentMethod: 'CARD' }),
  sale({ id: 'ORD-003', createdAt: '2026-07-05T12:00:00Z', status: 'voided' }),
];

const sampleDetail = {
  ...sale(),
  subtotal: { minor_units: 35000, currency: 'IDR' },
  taxTotal: { minor_units: 0, currency: 'IDR' },
  tenderedMinor: 50000,
  displayCode: null,
  taxEstimateNote: null,
  fakturPajak: null,
  statutoryNumber: null,
  discountPercent: 0,
  discountLabel: null,
  tipMinor: 0,
  serviceChargeMinor: 0,
  refundedQtyByLine: {},
  lines: [
    {
      id: 'line-1', sale_id: 'ORD-001', sku: 'SKU-001', qty: 2,
      unit_price: { minor_units: 3500, currency: 'IDR' },
      line_total: { minor_units: 7000, currency: 'IDR' },
      line_position: 1,
      tax_amount: { minor_units: 0, currency: 'IDR' },
      tax_rate_id: null, tax_breakdown_json: null, serial_number: null, course: null,
      modifiers_json: null,
    },
  ],
};

type MockList = ReturnType<typeof vi.fn>;
const listRows = (items: unknown[]): { sales: unknown[]; salesHistoryCapped: boolean } => ({
  sales: items,
  salesHistoryCapped: false,
});

async function renderList(items: unknown[] = sampleSales) {
  (mockListSalesScoped as MockList).mockResolvedValue(listRows(items));
  const view = await renderWithFluent(<VoidOrdersScreen />, salesFtl, sharedFtl);
  await waitFor(() => { expect(screen.getByText(/ORD-001/)).toBeInTheDocument(); });
  return view;
}

async function openDetail() {
  const user = userEvent.setup();
  await user.click(screen.getAllByRole('button', { name: /^view/i })[0]!);
  await waitFor(() => { expect(screen.getByText('SKU-001')).toBeInTheDocument(); });
  return user;
}

describe('VoidOrdersScreen — search, paging and the failure arms', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockListSalesScoped.mockResolvedValue(listRows(sampleSales));
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockVoidSale.mockResolvedValue({});
  });

  it('narrows the rows by order id or payment method, then says nothing matched', async () => {
    const user = userEvent.setup();
    await renderList();

    const search = screen.getByRole('searchbox');
    await user.type(search, 'card');

    // The filter reads the payment method as well as the id (:238-:245).
    expect(screen.getByText(/ORD-002/)).toBeInTheDocument();
    expect(screen.queryByText(/ORD-001/)).toBeNull();
    expect(screen.queryByText(/ORD-003/)).toBeNull();

    await user.clear(search);
    await user.type(search, 'zzz-no-such-order');
    expect(screen.getByText('No orders match the current filters.')).toBeInTheDocument();
  });

  it('shows a pending sale with the warning badge, not the active one', async () => {
    await renderList([sale({ status: 'pending' })]);
    const row = document.querySelectorAll('tbody tr')[0];
    expect(row?.textContent).toContain('Pending');
    expect(row?.textContent).not.toContain('Active');
  });

  it('pages a long list and comes back', async () => {
    // LIST_PAGE_SIZE is 50 (ui/src/utils/list-policy.ts:20), so 60 rows are two
    // pages: page 2 is only reachable through the pager itself.
    const many = Array.from({ length: 60 }, (_, i) =>
      sale({ id: 'ORD-' + String(i).padStart(3, '0') }),
    );
    const user = userEvent.setup();
    await renderList(many);

    expect(screen.getByText('1 / 2')).toBeInTheDocument();
    expect(screen.queryByText(/ORD-059/)).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Next page' }));
    expect(screen.getByText('2 / 2')).toBeInTheDocument();
    expect(screen.getByText(/ORD-059/)).toBeInTheDocument();
    expect(screen.queryByText(/ORD-001/)).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Previous page' }));
    expect(screen.getByText('1 / 2')).toBeInTheDocument();
    expect(screen.getByText(/ORD-001/)).toBeInTheDocument();
  });

  it('opens the detail from the row\u2019s own Void button', async () => {
    const user = userEvent.setup();
    await renderList();

    // A second entry point into the same detail view; the aria-label carries the id.
    await user.click(screen.getByRole('button', { name: /^Void order ORD-001$/ }));

    await waitFor(() => { expect(screen.getByText('SKU-001')).toBeInTheDocument(); });
    expect(mockGetSaleScoped).toHaveBeenCalledWith('session-1', 'ORD-001');
  });

  it('reports a failed list read and re-reads on Retry', async () => {
    mockListSalesScoped.mockRejectedValueOnce(new Error('db is locked'));
    const user = userEvent.setup();
    await renderWithFluent(<VoidOrdersScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('Failed to load orders')).toBeInTheDocument();
    });
    // The raw bridge text stays out of the UI (ERR-05).
    expect(screen.queryByText(/db is locked/)).toBeNull();

    await user.click(screen.getByRole('button', { name: /retry/i }));
    await waitFor(() => { expect(screen.getByText(/ORD-001/)).toBeInTheDocument(); });
  });

  it('distinguishes an unreadable sale from a missing one, and goes back', async () => {
    mockGetSaleScoped.mockRejectedValueOnce(new Error('read timed out'));
    const user = userEvent.setup();
    await renderList();
    await user.click(screen.getAllByRole('button', { name: /^view/i })[0]!);

    await waitFor(() => {
      expect(screen.getByText('Failed to load orders')).toBeInTheDocument();
    });
    // 'Order not found.' is a claim about the database; the read never answered.
    expect(screen.queryByText('Order not found.')).toBeNull();

    await user.click(screen.getByRole('button', { name: /go back/i }));
    expect(screen.getByText(/ORD-001/)).toBeInTheDocument();
    expect(mockGetSaleScoped).toHaveBeenCalledTimes(1);
  });

  it('voids with the operator\u2019s own reason, trimmed', async () => {
    const user = userEvent.setup();
    await renderList();
    await openDetail();

    const reasonSelect = screen.getByDisplayValue(/Select a reason/i);
    await user.selectOptions(reasonSelect, 'other');

    const confirm = screen.getByRole('button', { name: /confirm void/i });
    expect(confirm).toBeDisabled();

    // The field's name is the attribute-only Fluent message ("Custom void reason").
    const custom = screen.getByRole('textbox', { name: /custom void reason/i });
    await user.type(custom, '  Customer walked away  ');
    // The trailing whitespace only exists in the field; the write carries the trim.
    await user.click(confirm);

    await waitFor(() => {
      expect(mockVoidSale).toHaveBeenCalledWith(
        'session-1',
        'ORD-001',
        'Customer walked away',
      );
    });
  });
});
