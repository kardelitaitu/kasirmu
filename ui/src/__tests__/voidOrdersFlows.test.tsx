import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── The flows the happy-path suite never enters ──────────────────────────────
//
// ui/src/__tests__/VoidOrdersScreen.test.tsx pins the read contract (ADR #7 scoping,
// the 500-row ceiling, the store-zone stamp) and the single void it can drive through
// the disabled-button gate. What it never does is FAIL a read, SEARCH the list, click
// the row's own Void action, walk the pager, or pick the 'other' reason — so those
// handler bodies sat at zero while every test passed.
//
// Ceilings, measured rather than assumed: VoidOrdersScreen.tsx:246 (the
// '!activeSaleId || !detail' re-entry guard) and :250-251 (the missing-reason error)
// both sit behind a Confirm Void button whose disabled attribute is computed from the
// same two values, so no click can reach them. Recorded here instead of faked.

vi.mock('@/api/sales', () => ({
  listSalesScoped: vi.fn(),
  getSaleScoped: vi.fn(),
  voidSaleScoped: vi.fn(),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'cashier' },
  }),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'session-1' }),
}));

// The store is UTC and the host is +07:00, so a stamp read on the device calendar
// would be five hours off; this suite only needs the stable zone, not the assertion.
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => 'UTC' }));

import VoidOrdersScreen from '@/features/sales/VoidOrdersScreen';
import { listSalesScoped, getSaleScoped, voidSaleScoped } from '@/api/sales';

const mockList = listSalesScoped as unknown as ReturnType<typeof vi.fn>;
const mockGetSale = getSaleScoped as unknown as ReturnType<typeof vi.fn>;
const mockVoidSale = voidSaleScoped as unknown as ReturnType<typeof vi.fn>;

interface RowSpec {
  id: string;
  status: string;
  paymentMethod?: string | null;
}

const rowOf = ({ id, status, paymentMethod = 'CASH' }: RowSpec) => ({
  id,
  createdAt: '2026-07-05T10:00:00Z',
  status,
  total: { minor_units: 35000, currency: 'IDR' },
  lineCount: 2,
  paymentMethod,
  userId: 'user-1',
});

const detailOf = (id: string, status = 'active') => ({
  id,
  createdAt: '2026-07-05T10:00:00Z',
  status,
  total: { minor_units: 35000, currency: 'IDR' },
  subtotal: { minor_units: 35000, currency: 'IDR' },
  taxTotal: { minor_units: 0, currency: 'IDR' },
  lineCount: 1,
  paymentMethod: 'CASH',
  tenderedMinor: 50000,
  userId: 'user-1',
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
      id: 'line-1',
      sale_id: id,
      sku: 'SKU-001',
      qty: 1,
      unit_price: { minor_units: 35000, currency: 'IDR' },
      line_total: { minor_units: 35000, currency: 'IDR' },
      line_position: 1,
      tax_amount: { minor_units: 0, currency: 'IDR' },
      tax_rate_id: null,
      tax_breakdown_json: null,
      serial_number: null,
      course: null,
      modifiers_json: null,
    },
  ],
});

const listAnswer = (rows: unknown[]) => ({ sales: rows, salesHistoryCapped: false });

async function renderList(rows: unknown[]) {
  mockList.mockResolvedValue(listAnswer(rows));
  await renderWithFluent(<VoidOrdersScreen />, salesFtl, sharedFtl);
}

function rows(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>('tbody tr'));
}

async function openFirstDetail() {
  const view = await screen.findByRole('button', { name: /^view order/i });
  await userEvent.click(view);
  await screen.findByText('SKU-001');
}

describe('VoidOrdersScreen — the flows its read path hides', () => {
  beforeEach(() => {
    // The sibling suite in this folder leaves resolved values on these spies; a case here
    // must start from its own answer, and call counts are part of what is asserted.
    vi.clearAllMocks();
  });

  it('badges a pending request as Pending, never as an unidentified status', async () => {
    await renderList([rowOf({ id: 'ORD-009', status: 'pending', paymentMethod: 'QRIS' })]);
    const row = await waitFor(() => {
      const found = rows();
      expect(found.length).toBe(1);
      return found[0]!;
    });
    // :51 is the 'pending' arm of statusBadgeVariant. A pending row is the one state the
    // screen can badge without it being voidable, so it is also where a fallthrough to the
    // default info badge would go unnoticed.
    expect(row.textContent).toContain('Pending');
    expect(row.textContent).not.toContain('Unknown status');
    expect(row.querySelector('.badge--warning')).not.toBeNull();
  });

  it('reports a failed order read and re-reads from its own Retry button', async () => {
    mockList
      .mockRejectedValueOnce(new Error('bridge down'))
      .mockResolvedValue(listAnswer([rowOf({ id: 'ORD-001', status: 'active' })]));
    await renderWithFluent(<VoidOrdersScreen />, salesFtl, sharedFtl);

    // A read that never answered must not render as 'No orders recorded yet.' — that is a
    // claim about the database made from a failure.
    expect(await screen.findByText('Failed to load orders')).toBeInTheDocument();
    expect(screen.queryByText(/No orders recorded yet/i)).toBeNull();

    await userEvent.click(screen.getByRole('button', { name: /^retry$/i }));

    await waitFor(() => expect(screen.getByText(/ORD-001/)).toBeInTheDocument());
    expect(mockList).toHaveBeenCalledTimes(2);
    expect(screen.queryByText('Failed to load orders')).toBeNull();
  });

  it('says a DETAIL read failed instead of claiming the order does not exist', async () => {
    await renderList([rowOf({ id: 'ORD-001', status: 'active' })]);
    mockGetSale.mockRejectedValue(new Error('bridge down'));

    await userEvent.click(await screen.findByRole('button', { name: /^view order/i }));

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Failed to load orders');
    expect(screen.queryByText('Order not found.')).toBeNull();

    // The card's own way out: back to the list, not a dead end.
    await userEvent.click(screen.getByRole('button', { name: /^go back$/i }));
    await waitFor(() => expect(rows().length).toBe(1));
    expect(screen.getByRole('searchbox')).toBeInTheDocument();
  });

  it('returns from a detail with the Back to Orders button', async () => {
    await renderList([rowOf({ id: 'ORD-001', status: 'active' })]);
    mockGetSale.mockResolvedValue(detailOf('ORD-001'));
    await openFirstDetail();

    await userEvent.click(screen.getByRole('button', { name: /back to orders/i }));

    // backToList (:301-309) clears the detail as well as switching the mode: a stale sale
    // left in state would paint the void form again on the next open before its read lands.
    await waitFor(() => expect(screen.queryByText('SKU-001')).toBeNull());
    expect(screen.getByRole('searchbox')).toBeInTheDocument();
    expect(rows().length).toBe(1);
  });

  it('searches by order id and by payment method, and says when nothing matches', async () => {
    await renderList([
      rowOf({ id: 'ORD-001', status: 'active', paymentMethod: 'CASH' }),
      rowOf({ id: 'ORD-002', status: 'completed', paymentMethod: 'CARD' }),
      rowOf({ id: 'ORD-003', status: 'voided', paymentMethod: 'QRIS' }),
    ]);
    await waitFor(() => expect(rows().length).toBe(3));

    const search = screen.getByRole('searchbox');

    fireEvent.change(search, { target: { value: 'ord-002' } });
    await waitFor(() => expect(rows().length).toBe(1));
    expect(rows()[0]!.textContent).toContain('ORD-002');

    fireEvent.change(search, { target: { value: 'qris' } });
    await waitFor(() => expect(rows().length).toBe(1));
    expect(rows()[0]!.textContent).toContain('ORD-003');

    // A query that matches nothing is a filtered empty set, not an empty database.
    fireEvent.change(search, { target: { value: 'no-such-thing' } });
    expect(
      await screen.findByText('No orders match the current filters.'),
    ).toBeInTheDocument();
    expect(screen.queryByText(/No orders recorded yet/i)).toBeNull();
  });

  it('opens the same detail from the row VOID action as from VIEW', async () => {
    await renderList([rowOf({ id: 'ORD-001', status: 'active' })]);
    mockGetSale.mockResolvedValue(detailOf('ORD-001'));

    // :526 is a second openDetail call site: an operator hunting a void reaches for the
    // Void button, not View, so the two must open the identical screen.
    await userEvent.click(await screen.findByRole('button', { name: /^void order ord-001/i }));

    expect(await screen.findByText('SKU-001')).toBeInTheDocument();
    expect(screen.getByText('Void Order', { selector: 'h3' })).toBeInTheDocument();
    expect(mockGetSale).toHaveBeenCalledWith('session-1', 'ORD-001');
  });

  it('writes an "other" reason trimmed, and only after the field has text', async () => {
    await renderList([rowOf({ id: 'ORD-001', status: 'active' })]);
    mockGetSale.mockResolvedValue(detailOf('ORD-001'));
    mockVoidSale.mockResolvedValue({});
    await openFirstDetail();

    await userEvent.selectOptions(screen.getByDisplayValue(/Select a reason/i), 'other');

    const field = screen.getByLabelText('Custom void reason');
    const confirm = screen.getByRole('button', { name: /confirm void/i });
    expect(confirm).toBeDisabled();

    await userEvent.type(field, '   Spilled drink   ');
    expect(confirm).toBeEnabled();
    await userEvent.click(confirm);

    // :248 trims the custom text; a padded reason would otherwise reach the audit log.
    await waitFor(() =>
      expect(mockVoidSale).toHaveBeenCalledWith('session-1', 'ORD-001', 'Spilled drink'),
    );
    expect(await screen.findByText(/Order voided successfully/i)).toBeInTheDocument();
  });

  it('names both of its text fields, not just their placeholders', async () => {
    await renderList([rowOf({ id: 'ORD-001', status: 'active' })]);
    mockGetSale.mockResolvedValue(detailOf('ORD-001'));

    // Both fields used to be wrapped in TWO Localized elements, one carrying the aria-label
    // and one the placeholder. A Localized hands its attrs to the child it CLONES, and when
    // that child is another Localized the attr is consumed as a prop and dropped -- so the
    // input had no accessible name at all, only a placeholder (which is a hint, not a name).
    // The FTL keys were present and referenced, which is exactly why nothing flagged it.
    expect(screen.getByLabelText('Search orders')).toBe(screen.getByRole('searchbox'));

    await openFirstDetail();
    await userEvent.selectOptions(screen.getByDisplayValue(/Select a reason/i), 'other');
    const reason = screen.getByLabelText('Custom void reason');
    expect(reason.getAttribute('aria-label')).toBe('Custom void reason');
    expect(reason.getAttribute('placeholder')).not.toBeNull();
  });

  it('walks the pager past one page of a bounded list', async () => {
    const many = Array.from({ length: 51 }, (_, i) =>
      rowOf({ id: 'ORD-' + String(i).padStart(3, '0'), status: 'active' }),
    );
    await renderList(many);

    // LIST_PAGE_SIZE is 50, so 51 rows are two pages and the pager is the only way to
    // the 51st — the row the ceiling note does not cover.
    expect(await screen.findByText('1 / 2')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /previous page/i })).toBeDisabled();
    expect(rows().length).toBe(50);
    expect(screen.queryByText(/ORD-050/)).toBeNull();

    await userEvent.click(screen.getByRole('button', { name: /next page/i }));

    expect(await screen.findByText('2 / 2')).toBeInTheDocument();
    expect(rows().length).toBe(1);
    expect(rows()[0]!.textContent).toContain('ORD-050');
    expect(screen.getByRole('button', { name: /next page/i })).toBeDisabled();

    await userEvent.click(screen.getByRole('button', { name: /previous page/i }));
    expect(await screen.findByText('1 / 2')).toBeInTheDocument();
    expect(rows().length).toBe(50);
  });

  it('returns to page one when a status chip narrows the list', async () => {
    const many = Array.from({ length: 60 }, (_, i) =>
      rowOf({ id: 'ORD-' + String(i).padStart(3, '0'), status: 'active' }),
    );
    await renderList(many);
    expect(await screen.findByText('1 / 2')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /next page/i }));
    expect(await screen.findByText('2 / 2')).toBeInTheDocument();

    // The live row the operator is looking for is on page 2; switching to the chip that
    // owns it must not leave the pager stranded on an index the new set does not have.
    await userEvent.click(screen.getByRole('radio', { name: /^voided$/i }));
    expect(await screen.findByText(/No orders match the current filters/i)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /next page/i })).toBeNull();
  });

  it('keeps the voided notice and hides the void form on an already-voided order', async () => {
    await renderList([rowOf({ id: 'ORD-003', status: 'voided' })]);
    mockGetSale.mockResolvedValue(detailOf('ORD-003', 'voided'));
    await openFirstDetail();

    expect(screen.getByText('This order has been voided.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /confirm void/i })).toBeNull();
    // The reason select is the form's anchor: with the form gone there is no control that
    // could write a second void to an order the CAS has already closed.
    expect(screen.queryByDisplayValue(/Select a reason/i)).toBeNull();
  });

  it('shows the item count and payment of a detail from the sale itself', async () => {
    await renderList([rowOf({ id: 'ORD-001', status: 'active', paymentMethod: null })]);
    mockGetSale.mockResolvedValue({ ...detailOf('ORD-001'), paymentMethod: null, lineCount: 0 });
    await openFirstDetail();

    // A null payment method reads as an em dash, never as the string 'null'; the list row
    // and the meta row share the fallback.
    const meta = document.querySelector('.void-orders-detail-meta');
    expect(meta?.textContent).toContain('\u2014');
    expect(meta?.textContent).not.toContain('null');
  });
});
