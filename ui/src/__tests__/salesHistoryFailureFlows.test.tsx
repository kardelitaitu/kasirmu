//! SalesHistoryScreen — the failure and guard arms the read-only suite never drove.
//!
//! The sibling SalesHistoryScreen.test.tsx owns rendering, filtering and the happy
//! paths. This file exists for the branches measured uncovered on 2026-12-26
//! (429/465 statements): the cold-load failure banner and its Retry, the upgrade
//! CTA, a refused void, the e-Faktur stamp guards, a refused faktur pengganti and
//! statutory invoice, the cashier-name fallback, the detail skeleton and a failed
//! reprint. Each case names the arm it pays for.
//!
//! Fifteen statements on this screen are guards no DOM path can reach, recorded here
//! rather than faked (measured 450/465 after this file):
//!   • :512 the void handler's `!voidTarget` guard — the confirm button only renders
//!     inside the block that already requires voidTarget.
//!   • :703, :762, :831, :885, :912 the `!detail` guards in the reprint, stamp,
//!     faktur-pengganti, statutory-invoice and refund handlers — every one of those
//!     controls is rendered from the detail body, so `detail` cannot be null by the
//!     time the handler runs.
//!   • :759-760, :828-829, :882-883 the missing-session guards in the same handlers —
//!     the drawer only opens with a token and the token is not reactive state.
//!   • :765 the stamp handler's own 13-digit guard — the confirm button is DISABLED
//!     below 13 digits, and React swallows synthetic clicks on a disabled button even
//!     after the attribute is removed, so it is defence-in-depth.
//!   • :590 the sort switch default — SortKey is a closed union and every member has a
//!     case, so the default is type-unreachable by construction.
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, waitFor, act, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/api/sales', () => ({
  listSalesScoped: vi.fn(),
  getSaleScoped: vi.fn(),
  printSalesReceipt: vi.fn(),
  listRefundsScoped: vi.fn(),
  voidSaleScoped: vi.fn(),
  stampFakturPajakScoped: vi.fn(),
  createFakturPenggantiScoped: vi.fn(),
  issueTaxInvoiceScoped: vi.fn(),
  getSaleStatutoryNumberScoped: vi.fn(),
}));

vi.mock('@/api/staff', () => ({ listStaffScoped: vi.fn() }));
vi.mock('@/api/reports', () => ({ getSaleLineMarginsScoped: vi.fn() }));
vi.mock('@/utils/upgrade', () => ({ openUpgradePricing: vi.fn() }));

// The token is mutable so the no-session guards can be reached; the screen reads it
// through WorkspaceContext.
const tokenRef = vi.hoisted(() => ({ current: 'session-1' as string | null }));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', display_name: 'Cashier', role_name: 'manager' },
    isManager: true,
    hasPermission: (_perm: string, fallback: boolean) => fallback,
  }),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: tokenRef.current }),
}));

vi.mock('@/features/sales/RefundModal', () => ({
  default: ({ onClose }: { onClose: () => void }) => (
    <div role="dialog" aria-label="refund-modal">
      <button onClick={onClose}>Close Refund</button>
    </div>
  ),
}));

import SalesHistoryScreen from '@/features/sales/SalesHistoryScreen';
import {
  listSalesScoped,
  getSaleScoped,
  printSalesReceipt,
  listRefundsScoped,
  voidSaleScoped,
  stampFakturPajakScoped,
  createFakturPenggantiScoped,
  issueTaxInvoiceScoped,
  type SaleDetail,
} from '@/api/sales';
import { listStaffScoped } from '@/api/staff';
import { getSaleLineMarginsScoped } from '@/api/reports';
import { openUpgradePricing } from '@/utils/upgrade';

const mockListSales = listSalesScoped as unknown as ReturnType<typeof vi.fn>;
const mockGetSale = getSaleScoped as unknown as ReturnType<typeof vi.fn>;
const mockPrint = printSalesReceipt as unknown as ReturnType<typeof vi.fn>;
const mockListRefunds = listRefundsScoped as unknown as ReturnType<typeof vi.fn>;
const mockVoid = voidSaleScoped as unknown as ReturnType<typeof vi.fn>;
const mockStamp = stampFakturPajakScoped as unknown as ReturnType<typeof vi.fn>;
const mockPengganti = createFakturPenggantiScoped as unknown as ReturnType<typeof vi.fn>;
const mockIssue = issueTaxInvoiceScoped as unknown as ReturnType<typeof vi.fn>;
const mockListStaff = listStaffScoped as unknown as ReturnType<typeof vi.fn>;
const mockMargins = getSaleLineMarginsScoped as unknown as ReturnType<typeof vi.fn>;
const mockUpgrade = openUpgradePricing as unknown as ReturnType<typeof vi.fn>;
const sales = [
  {
    id: 'sale-001-aaaa-bbbb-cccc-ddddeeee',
    status: 'completed',
    createdAt: '2026-07-07T10:00:00.000Z',
    total: { minor_units: 50000, currency: 'IDR' },
    lineCount: 1,
    paymentMethod: 'cash',
    userId: 'user-1',
  },
];

const detail: SaleDetail = {
  id: 'sale-001-aaaa-bbbb-cccc-ddddeeee',
  status: 'completed',
  createdAt: '2026-07-07T10:00:00.000Z',
  total: { minor_units: 50000, currency: 'IDR' },
  subtotal: { minor_units: 50000, currency: 'IDR' },
  taxTotal: { minor_units: 0, currency: 'IDR' },
  lineCount: 1,
  paymentMethod: 'cash',
  userId: 'user-1',
  tenderedMinor: 100000,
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
      sale_id: 'sale-001-aaaa-bbbb-cccc-ddddeeee',
      sku: 'SKU-001',
      qty: 1,
      unit_price: { minor_units: 50000, currency: 'IDR' },
      line_total: { minor_units: 50000, currency: 'IDR' },
      line_position: 1,
      tax_amount: { minor_units: 0, currency: 'IDR' },
      tax_rate_id: null,
      tax_breakdown_json: null,
      serial_number: null,
      course: null,
      modifiers_json: null,
    },
  ],
};

function renderScreen() {
  return renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
}

async function openDetailPanel() {
  const view = renderScreen();
  await waitFor(() =>
    expect(view.container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0),
  );
  await userEvent.click(view.container.querySelector('.sales-history-row-wrap') as HTMLElement);
  // The title now paints with the skeleton, so it is NOT a signal that the sale
  // arrived. The typed body is: it only renders once `detail` is set.
  await waitFor(() => expect(document.querySelector('.sales-history-modal-body')).not.toBeNull());
  return view;
}
describe('SalesHistoryScreen — failure arms and guards', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tokenRef.current = 'session-1';
    mockListSales.mockResolvedValue({ sales, salesHistoryCapped: false });
    mockListStaff.mockResolvedValue([{ id: 'user-1', display_name: 'Alice' }]);
    mockMargins.mockResolvedValue([]);
    mockGetSale.mockResolvedValue(detail);
    mockListRefunds.mockResolvedValue([]);
  });

  it('reports a cold-load failure instead of an empty database, and Retry re-reads', async () => {
    mockListSales.mockRejectedValueOnce(new Error('database is locked'));
    renderScreen();

    const banner = await screen.findByText('Failed to load sales history');
    expect(banner).toBeInTheDocument();
    // LOAD-02: an empty table with no explanation reads as no sales today.
    expect(screen.queryByText('No sales recorded yet')).not.toBeInTheDocument();

    mockListSales.mockResolvedValue({ sales, salesHistoryCapped: false });
    await userEvent.click(screen.getByRole('button', { name: /retry/i }));

    await waitFor(() => expect(screen.queryByText('Failed to load sales history')).not.toBeInTheDocument());
    expect(screen.getAllByText('Alice').length).toBeGreaterThanOrEqual(1);
  });

  it('opens the pricing page from the history-cap teaser', async () => {
    mockListSales.mockResolvedValue({ sales, salesHistoryCapped: true });
    renderScreen();

    await userEvent.click(await screen.findByRole('button', { name: /upgrade/i }));

    expect(mockUpgrade).toHaveBeenCalledTimes(1);
  });

  it('reports a refused void over the still-open overlay', async () => {
    mockVoid.mockRejectedValue(new Error('sale already voided'));
    const view = renderScreen();
    await waitFor(() =>
      expect(view.container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0),
    );

    const row = view.container.querySelector('.sales-history-row-wrap') as HTMLElement;
    fireEvent.touchStart(row, { touches: [{ clientX: 200, clientY: 10 }] });
    fireEvent.touchEnd(row, { changedTouches: [{ clientX: 40, clientY: 10 }] });
    await userEvent.click(await screen.findByText('Void'));

    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /confirm/i }));
    });

    // ERR-10: the mapped sentence, never the backend text.
    expect(await screen.findByText('Failed to void order')).toBeInTheDocument();
    expect(screen.queryByText(/sale already voided/)).not.toBeInTheDocument();
  });

  it('reports a refused stamp on a fully typed NSFP', async () => {
    await openDetailPanel();

    await userEvent.click(await screen.findByRole('button', { name: 'Input e-Faktur NSFP' }));
    const field = document.getElementById('stamp-nsfp') as HTMLInputElement;
    fireEvent.change(field, { target: { value: '0123456789012' } });
    mockStamp.mockRejectedValue(new Error('DJP unreachable'));

    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Stamp e-Faktur' }));
    });

    // ERR-10: the mapped sentence, never the backend text.
    expect(await screen.findByText('Failed to stamp the e-Faktur NSFP')).toBeInTheDocument();
    expect(screen.queryByText(/DJP unreachable/)).not.toBeInTheDocument();
    expect(mockStamp).toHaveBeenCalledWith('session-1', {
      saleId: detail.id,
      nsfp: '0123456789012',
      kodeTransaksi: '01',
    });
  });
  it('reports a refused Faktur Pengganti', async () => {
    mockGetSale.mockResolvedValue({
      ...detail,
      fakturPajak: { status: '00', nsfp: '0123456789012', kodeTransaksi: '01', formatted: '010.000-00.01234567' },
    } as SaleDetail);
    mockPengganti.mockRejectedValue(new Error('status tidak valid'));

    await openDetailPanel();
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Create Faktur Pengganti' }));
    });

    expect(await screen.findByText('Failed to create the Faktur Pengganti')).toBeInTheDocument();
    expect(screen.queryByText(/status tidak valid/)).not.toBeInTheDocument();
  });

  it('reports a refused statutory tax invoice', async () => {
    mockIssue.mockRejectedValue(new Error('NPWP not registered'));

    await openDetailPanel();
    expect(screen.getByText('No statutory tax invoice issued')).toBeInTheDocument();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Issue Tax Invoice' }));
    });

    expect(await screen.findByText('Failed to issue the statutory tax invoice')).toBeInTheDocument();
  });

  it('prints an em dash for a cashier it cannot resolve, never a truncated id', async () => {
    // The roster read failed: staff is empty and staffUnknown is set, so a row
    // whose userId is unknown must not print a truncated id as if it were a name.
    mockListStaff.mockRejectedValue(new Error('offline'));
    mockListSales.mockResolvedValue({
      sales: [{ ...sales[0], userId: 'unknown-user-id' }],
      salesHistoryCapped: false,
    });
    renderScreen();

    await waitFor(() => expect(screen.getAllByText('—').length).toBeGreaterThan(0));
    expect(screen.queryByText('unknown-')).not.toBeInTheDocument();
  });

  it('shows the detail skeleton instead of a dead tap while the first read is in flight', async () => {
    // A cold open sets `detailLoading` immediately but cannot set `detail` until the
    // sale read answers. Before this suite, the panel was gated on `detail` alone, so
    // that whole window rendered NOTHING — the tap looked dead, which is the exact
    // failure the skeleton was built for. The margin read never settles here, so the
    // window stays open and the skeleton is observed rather than raced.
    mockMargins.mockReturnValue(new Promise(() => {}));
    const view = renderScreen();
    await waitFor(() =>
      expect(view.container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0),
    );

    await userEvent.click(view.container.querySelector('.sales-history-row-wrap') as HTMLElement);

    await waitFor(() =>
      expect(view.container.querySelectorAll('.sales-history-detail-skeleton-item').length).toBe(6),
    );
    // The drawer is genuinely open, not a stray skeleton: it carries its own chrome.
    expect(screen.getByText('Sale Detail')).toBeTruthy();
    expect(view.container.querySelector('.sales-history-overlay--exiting')).toBeNull();
    // And the typed body has NOT been painted with a half-loaded sale.
    expect(view.container.querySelector('.sales-history-modal-body')).toBeNull();
  });

  it('reports a failed reprint instead of a button that does nothing', async () => {
    mockPrint.mockRejectedValue(new Error('printer offline'));

    await openDetailPanel();
    await userEvent.click(screen.getByRole('button', { name: 'Reprint Receipt' }));

    // ERR-10 shape: the mapped sentence, not the raw driver message.
    expect(
      await screen.findByText('Nothing was printed — check that a printer is set up and reachable'),
    ).toBeInTheDocument();
  });

  it('reports an open that throws unexpectedly instead of leaving the tap dead', async () => {
    // The three reads are settled through settleRead, so a rejection is absorbed. What
    // settles nothing is a read that throws SYNCHRONOUSLY while its arguments are
    // evaluated — that bypasses settleRead entirely and lands in openDetail's catch.
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    mockMargins.mockImplementation(() => {
      throw new Error('margin report crashed before returning a promise');
    });
    const view = renderScreen();
    await waitFor(() =>
      expect(view.container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0),
    );

    await userEvent.click(view.container.querySelector('.sales-history-row-wrap') as HTMLElement);

    expect(await screen.findByTestId('sales-history-detail-load-failed')).toBeInTheDocument();
    // Both surfaces carry it: the sticky banner and the transient toast.
    expect(screen.getAllByText('Could not open this sale — tap it again to retry').length).toBeGreaterThanOrEqual(2);
    expect(spy).toHaveBeenCalled();
  });

  it('prints an em dash for a sale that records no cashier at all', async () => {
    mockListSales.mockResolvedValue({
      sales: [{ ...sales[0], userId: null }],
      salesHistoryCapped: false,
    });
    renderScreen();

    await waitFor(() => expect(screen.getAllByText('—').length).toBeGreaterThan(0));
  });

  it('renders one modifier pill only for a real list, never for empty or broken json', async () => {
    mockGetSale.mockResolvedValue({
      ...detail,
      lines: [
        { ...detail.lines[0], modifiers_json: '[]' },
        { ...detail.lines[0], id: 'line-2', modifiers_json: '{not json' },
        { ...detail.lines[0], id: 'line-3', modifiers_json: JSON.stringify([{ name: 'Ice', choice: 'Less' }]) },
      ],
    } as SaleDetail);

    const view = await openDetailPanel();

    await waitFor(() =>
      expect(view.container.querySelectorAll('.sales-history-line-modifier-pill').length).toBe(1),
    );
    expect(screen.getByText('Less')).toBeInTheDocument();
  });

  it('carries a typed void reason into the write', async () => {
    mockVoid.mockResolvedValue(undefined);
    const view = renderScreen();
    await waitFor(() =>
      expect(view.container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0),
    );
    const row = view.container.querySelector('.sales-history-row-wrap') as HTMLElement;
    fireEvent.touchStart(row, { touches: [{ clientX: 200, clientY: 10 }] });
    fireEvent.touchEnd(row, { changedTouches: [{ clientX: 40, clientY: 10 }] });
    await userEvent.click(await screen.findByText('Void'));

    const reason = document.getElementById('sh-void-reason') as HTMLInputElement;
    await userEvent.type(reason, 'customer changed mind');
    expect(reason.value).toBe('customer changed mind');

    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /confirm/i }));
    });

    await waitFor(() => expect(mockVoid).toHaveBeenCalledTimes(1));
    expect(mockVoid.mock.calls[0]!).toContain('customer changed mind');
  });

  it('stamps with the transaction code the operator picked, not the default', async () => {
    mockStamp.mockResolvedValue({ status: '00', nsfp: '0123456789012', kodeTransaksi: '06' });
    await openDetailPanel();
    await userEvent.click(await screen.findByRole('button', { name: 'Input e-Faktur NSFP' }));

    const kode = document.getElementById('stamp-kode-transaksi') as HTMLSelectElement;
    fireEvent.change(kode, { target: { value: '06' } });
    expect(kode.value).toBe('06');
    fireEvent.change(document.getElementById('stamp-nsfp') as HTMLInputElement, {
      target: { value: '0123456789012' },
    });

    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Stamp e-Faktur' }));
    });

    await waitFor(() => expect(mockStamp).toHaveBeenCalledTimes(1));
    expect(mockStamp.mock.calls[0]![1]).toMatchObject({ kodeTransaksi: '06' });
  });

  it('does not start a second CSV export from a double tap inside one tick', async () => {
    // The disabled state only lands after a re-render, so two taps in one tick both
    // reach the handler. The ref is what stops the second file overwriting the first.
    const view = renderScreen();
    await waitFor(() =>
      expect(view.container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0),
    );
    const exportButton = await screen.findByRole('button', { name: 'Export CSV' });

    // jsdom has no URL.createObjectURL; the export builds a blob URL and clicks a link.
    const createObjectURL = vi.fn(() => 'blob:export');
    const revokeObjectURL = vi.fn();
    Object.assign(URL, { createObjectURL, revokeObjectURL });
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});

    await act(async () => {
      fireEvent.click(exportButton);
      fireEvent.click(exportButton);
    });

    await waitFor(() => expect(createObjectURL).toHaveBeenCalledTimes(1));
    expect(click).toHaveBeenCalledTimes(1);
    click.mockRestore();
  });

  it('treats an unreadable tax-estimate note as not estimated, never as estimated', async () => {
    // The note is core-authored JSON; a legacy or corrupted row must fall back to the
    // honest default (live-computed tax) rather than claim a stamp it cannot prove.
    mockGetSale.mockResolvedValue({
      ...detail,
      // The badge only renders beside a non-zero tax line.
      taxTotal: { minor_units: 5000, currency: 'IDR' },
      taxEstimateNote: '{not json',
    } as SaleDetail);

    await openDetailPanel();

    await waitFor(() => expect(screen.getByText('Reprint Receipt')).toBeInTheDocument());
    expect(screen.queryByText('Estimated')).not.toBeInTheDocument();
  });

  it('badges a sale whose tax note says the figure is estimated', async () => {
    mockGetSale.mockResolvedValue({
      ...detail,
      taxTotal: { minor_units: 5000, currency: 'IDR' },
      taxEstimateNote: JSON.stringify({ estimated: true }),
    } as SaleDetail);

    await openDetailPanel();

    expect(await screen.findByText('Estimated')).toBeInTheDocument();
  });
});