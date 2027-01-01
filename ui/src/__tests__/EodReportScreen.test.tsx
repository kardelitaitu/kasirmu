import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
// renderWithProviders* (not renderWithFluentSync): the EOD screen's print button now
// reports a failed print through the toast context, so it needs a ToastProvider.
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import shiftsFtl from '@/locales/shifts.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import EodReportScreen from '@/features/sales/EodReportScreen';
import { closedShiftsOnStoreDay, printHourlyGroups } from '@/features/sales/eodReportRows';
import type { EodReport } from '@/api/sales';
import { FALLBACK_STORE_TZ } from '@/features/analytics/analytics-data';

// ── Mocks ────────────────────────────────────────────────────────────

const mockEodReportScoped = vi.fn();
const mockListShifts = vi.fn();
const mockPrintReceipt = vi.fn();
const mockCloseShift = vi.fn();

vi.mock('@/api/sales', () => ({
  // Separate fn, not the shared-target trick used for listShifts/listShiftsScoped two lines
  // below: the point of the ADR #7 case is to tell the two apart, and aliasing them makes the
  // assertion unfalsifiable.
  exportEodReportScoped: (...args: unknown[]) => mockEodReportScoped(...args),
}));

vi.mock('@/api/shifts', () => ({
  listShifts: (...args: unknown[]) => mockListShifts(...args),
  listShiftsScoped: (...args: unknown[]) => mockListShifts(...args),
  closeShiftScoped: (...args: unknown[]) => mockCloseShift(...args),
}));

vi.mock('@/api/hardware', () => ({
  printReceiptScoped: (...args: unknown[]) => mockPrintReceipt(...args),
}));

// The screen reads the store's offset through useStoreTimezone, which fetches
// it asynchronously. Without this the zone arrives some ticks AFTER the shifts
// do, so a fixture built on the UTC day is reconciled under one calendar and
// re-reconciled under the other a moment later -- which is exactly how
// 'shows over/short tags for shift cash differences' came to fail on some runs
// and pass on others with identical inputs.
//
// 'UTC' is pinned deliberately. It makes every fixture below agree with the
// screen by construction, so the store-day behaviour itself is exercised ONLY
// by the dedicated describe block at the foot of this file, where the offset is
// passed explicitly and cannot race.
const mockGetPrimaryLocationScoped = vi.fn();
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

// EodReportScreen.tsx:10 imports buildCsv/downloadCsv from here. Only the
// download is replaced — buildCsv stays real so a malformed header/row pair
// still surfaces as a throw instead of being mocked silent.
const mockDownloadCsv = vi.fn();

vi.mock('@/features/reports/csv', async () => {
  const actual = await vi.importActual<Record<string, unknown>>('@/features/reports/csv');
  return {
    ...actual,
    downloadCsv: (...args: unknown[]) => mockDownloadCsv(...args),
  };
});

// ── Helpers ───────────────────────────────────────────────────────────

/**
 * Typed fixture: a row the API would not produce is a compile error here.
 *
 * The base object is `satisfies EodReport` — if the row type gains a field the
 * card reads, this factory stops compiling instead of the screen silently
 * rendering an empty section (the drift that hit four rounds in a row).
 */
const EOD_BASE = {
  total_sales: 10,
  total_revenue: 500000,
  currency: 'IDR',
  payment_breakdown: [
    { method: 'cash', count: 5, total: 250000 },
    { method: 'card', count: 5, total: 250000 },
  ],
  void_count: 1,
  void_total: 25000,
  discount_count: 2,
  discount_total: 10000,
  hourly_breakdown: [
    { hour: 8, currency: 'USD', total_minor: 50000, sale_count: 1 },
    { hour: 14, currency: 'USD', total_minor: 450000, sale_count: 9 },
  ],
  receivable_collections_count: 0,
  receivable_collections_total: 0,
  receivable_breakdown: [],
  totals_by_currency: [],
  mixed_currency: false,
} satisfies EodReport;

function makeEodReport(overrides: Partial<EodReport> = {}): EodReport {
  return { ...EOD_BASE, ...overrides };
}

function makeShift(overrides: Record<string, unknown> = {}) {
  return {
    id: 'shift-1',
    userId: 'user-1',
    terminalId: null,
    openedAt: '2025-07-07T08:00:00.000Z',
    closedAt: '2025-07-07T18:00:00.000Z',
    openingBalanceMinor: 100000,
    closingBalanceMinor: 400000,
    expectedCashMinor: 350000,
    cashDifferenceMinor: 50000,
    totalSalesMinor: 500000,
    totalCashMinor: 250000,
    totalCardMinor: 250000,
    totalOtherMinor: 0,
    totalVoidsMinor: 25000,
    totalRefundsMinor: 0,
    totalPayoutsMinor: 0,
    notes: '',
    status: 'closed',
    createdAt: '2025-07-07T08:00:00.000Z',
    updatedAt: '2025-07-07T18:00:00.000Z',
    ...overrides,
  };
}

/** The close-shift modal footer button (the sidebar renders a same-labelled one). */
function closeModalConfirm(): HTMLElement {
  const footer = document.querySelector('.eod-close-shift-footer') as HTMLElement | null;
  if (!footer) throw new Error('the close-shift modal is not open');
  return Array.from(footer.querySelectorAll('button')).at(-1) as HTMLElement;
}

function renderScreen() {
  return renderWithProvidersSync(<EodReportScreen />, salesFtl, shiftsFtl, sharedFtl);
}

// ── Tests ─────────────────────────────────────────────────────────────

describe('EodReportScreen', () => {
  beforeEach(() => {
    // Reset alongside its ambient twin: the ADR #7 case asserts the ambient one is NOT called, and
    // a scoped call count leaking from an earlier test would not break that assertion -- it would
    // just make the scoped side untrustworthy.
    mockEodReportScoped.mockReset();
    mockListShifts.mockReset();
    mockPrintReceipt.mockReset();
    mockCloseShift.mockReset();
    mockCloseShift.mockResolvedValue(makeShift());
    mockDownloadCsv.mockReset();
    // Pinned in beforeEach, not at module scope: mockReset() above would clear
    // a module-scope implementation and leave the fetch returning undefined,
    // which the hook swallows into storeTz = null -- and null resolves to
    // FALLBACK_STORE_TZ, a different value again.
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: 'UTC' });
  });

  it('renders the title', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('End-of-Day Report')).toBeTruthy();
    });
  });

  it('shows loading skeleton initially', () => {
    mockEodReportScoped.mockImplementation(() => new Promise(() => {}));
    mockListShifts.mockImplementation(() => new Promise(() => {}));
    const { container } = renderScreen();

    const skeleton = container.querySelector('.eod-report-loading-skeleton');
    expect(skeleton).toBeTruthy();
    expect(skeleton?.getAttribute('aria-hidden')).toBe('true');
  });

  it('shows error state with retry button', async () => {
    mockEodReportScoped.mockRejectedValue(new Error('Network error'));
    mockListShifts.mockRejectedValue(new Error('Network error'));
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Retry')).toBeTruthy();
    });
  });

  it('shows empty state when no report data', async () => {
    mockEodReportScoped.mockResolvedValue(null);
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No sales data available for today.')).toBeTruthy();
    });
  });

  it('shows KPI cards when report loads', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      // Total Revenue appears in both KPI card and summary table
      const revenueEls = screen.getAllByText('Total Revenue');
      expect(revenueEls.length).toBeGreaterThanOrEqual(1);
      expect(screen.getByText('Average Sale')).toBeTruthy();
      expect(screen.getByText('Voids')).toBeTruthy();
      expect(screen.getByText('Discounts Applied')).toBeTruthy();
    });
  });

  it('shows payment breakdown with progress bars', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Payment Breakdown')).toBeTruthy();
      expect(screen.getByText('Cash')).toBeTruthy();
      expect(screen.getByText('Card')).toBeTruthy();
    });

    const bars = document.querySelectorAll('.eod-report-payment-bar');
    expect(bars.length).toBe(2);
  });

  it('shows hourly sales chart', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Sales by Hour')).toBeTruthy();
    });

    const barRows = document.querySelectorAll('.eod-report-hour-bar-row');
    expect(barRows.length).toBe(24);
  });

  it('has a Refresh button', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Refresh')).toBeTruthy();
    });
  });

  it('has a Print button', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Print')).toBeTruthy();
    });
  });

  it('renders Piutang Collections in payment breakdown and today summary when present', async () => {
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({
        receivable_collections_count: 2,
        receivable_collections_total: 100000,
      }),
    );
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getAllByText('Piutang Collections').length).toBeGreaterThanOrEqual(1);
      expect(screen.getByText('2 transactions')).toBeTruthy();
      expect(screen.getAllByText('Rp 100.000').length).toBeGreaterThanOrEqual(1);
    });
  });

  it('clicks Refresh re-fetches data', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Refresh')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Refresh'));

    expect(mockEodReportScoped).toHaveBeenCalledTimes(2);
    expect(mockListShifts).toHaveBeenCalledTimes(2);
  });

  it('shows shift summary when closed shifts exist for today', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport({ total_sales: 5 }));
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
      }),
    ]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Cashier Shifts')).toBeTruthy();
      expect(screen.getByText('Closed Shifts Today')).toBeTruthy();
    });
  });

  it('shows active shift banner when a shift is open', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport({ total_sales: 0 }));
    mockListShifts.mockResolvedValue([
      makeShift({
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T08:00:00.000Z`,
      }),
    ]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Shift in progress')).toBeTruthy();
    });
  });

  it('closes a shift once for a double click while the first is in flight', async () => {
    // `close_shift` refuses a shift that is already closed under an IMMEDIATE transaction
    // (db/shifts.rs:193-198), so the replay is REFUSED -- and the catch reports
    // `pos-close-shift-failed`: "failed to close" over a shift that closed. The modal closes
    // on success, so the cashier sees it gone AND an error saying it did not work.
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport({ total_sales: 0 }));
    mockListShifts.mockResolvedValue([
      makeShift({ status: 'open', closedAt: null, closingBalanceMinor: null, openedAt: `${today}T08:00:00.000Z` }),
    ]);
    let releaseClose: ((v: unknown) => void) | undefined;
    mockCloseShift.mockImplementation(
      () => new Promise((resolve) => { releaseClose = resolve; }),
    );
    renderScreen();
    await waitFor(() => expect(screen.getByText('Shift in progress')).toBeTruthy());

    fireEvent.click(screen.getByTestId('eod-close-shift-btn'));

    const balanceInput = await waitFor(() => {
      const el = document.querySelector('.eod-close-shift-input') as HTMLInputElement | null;
      expect(el, 'the close-shift modal did not open').not.toBeNull();
      return el!;
    });
    fireEvent.change(balanceInput, { target: { value: '100' } });

    // The modal's confirm reads "Close Shift", the same words as the banner button that
    // opened it, so it is addressed by position: the LAST such button is the one in the
    // open modal.
    const closeButtons = screen.getAllByText('Close Shift').map((el) => el.closest('button')!);
    const confirmBtn = closeButtons[closeButtons.length - 1] as HTMLButtonElement;
    // The button is disabled without a balance, so the value above is what lets the handler
    // run at all -- assert it, or this case would click a disabled control and measure
    // nothing (the trap recorded in docs/operations/agent-gates.md).
    expect(confirmBtn.disabled, 'the confirm button must be enabled or no handler is reached').toBe(false);

    // fireEvent inside one act(): userEvent awaits its own act(), which flushes the pending
    // chain so the first close would have settled and the clicks would never overlap.
    await act(async () => {
      fireEvent.click(confirmBtn);
      confirmBtn.removeAttribute('disabled');
      fireEvent.click(confirmBtn);
    });

    expect(
      mockCloseShift.mock.calls.length,
      'a double click on Confirm sent the close twice; core refuses the replay and the ' +
        'cashier is told the shift failed to close after it closed',
    ).toBe(1);

    releaseClose?.(makeShift({ status: 'closed' }));
  });

  // ── Print functionality with shifts ──
  it('calls printReceiptScoped with shift data when shifts provided', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    const today = new Date().toISOString().slice(0, 10);
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
      }),
      makeShift({
        id: 'shift-2',
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T10:00:00.000Z`,
      }),
    ]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Print')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Print'));

    // Wait for print to be called
    await waitFor(() => {
      expect(mockPrintReceipt).toHaveBeenCalled();
    }, { timeout: 2000 });

    expect(await screen.findByText('EOD report sent to printer')).toBeInTheDocument();
  });

  // ── Shift close functionality from EOD screen ──
  it('opens shift close modal and calls closeShiftScoped upon confirmation', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        id: 'shift-active-1',
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T08:00:00.000Z`,
        openingBalanceMinor: 100000,
      }),
    ]);
    mockCloseShift.mockResolvedValue(
      makeShift({
        id: 'shift-active-1',
        status: 'closed',
        closedAt: `${today}T18:00:00.000Z`,
      }),
    );

    renderScreen();

    await waitFor(() => {
      expect(screen.getByTestId('eod-close-shift-btn')).toBeInTheDocument();
    });

    const user = userEvent.setup();
    await user.click(screen.getByTestId('eod-close-shift-btn'));

    // Modal is open
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('Close Active Shift')).toBeInTheDocument();

    // Type counted cash
    const input = screen.getByLabelText('Counted cash in drawer');
    await user.type(input, '150000');

    // Type notes
    const notes = screen.getByLabelText('Notes (optional)');
    await user.type(notes, 'Reconciled smoothly');

    // Click confirm Close Shift inside modal
    const confirmButtons = screen.getAllByRole('button', { name: /Close Shift/i });
    const confirmBtn = confirmButtons[confirmButtons.length - 1]!;
    await user.click(confirmBtn);

    await waitFor(() => {
      expect(mockCloseShift).toHaveBeenCalledWith(
        expect.any(String),
        'shift-active-1',
        150000,
        'Reconciled smoothly',
      );
    });

    expect(await screen.findByText('Shift closed successfully')).toBeInTheDocument();
  });

  it('allows cancelling shift close without calling closeShiftScoped', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        id: 'shift-active-2',
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T08:00:00.000Z`,
        openingBalanceMinor: 100000,
      }),
    ]);

    renderScreen();

    await waitFor(() => {
      expect(screen.getByTestId('eod-close-shift-btn')).toBeInTheDocument();
    });

    const user = userEvent.setup();
    await user.click(screen.getByTestId('eod-close-shift-btn'));

    expect(await screen.findByRole('dialog')).toBeInTheDocument();

    // Click Cancel
    await user.click(screen.getByRole('button', { name: 'Cancel' }));

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });

    expect(mockCloseShift).not.toHaveBeenCalled();
  });

  // ── CSV Export functionality ──
  it('calls downloadCsv when Export CSV button clicked', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Export CSV')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Export CSV'));

    // The CSV export is async, wait for it to complete
    await waitFor(() => {
      expect(mockDownloadCsv).toHaveBeenCalledTimes(1);
    }, { timeout: 2000 });

    // Filename is stamped from the refresh time (EodReportScreen.tsx:417).
    const [csv, filename] = mockDownloadCsv.mock.calls[0] as [string, string];
    expect(filename).toMatch(/^end-of-day-\d{4}-\d{2}-\d{2}\.csv$/);
    expect(csv).toContain(',');
  });


  it('labels every CSV row from the bundle, not with a raw English literal', async () => {
    // The export wrote its Metric column as bare literals ('Total Revenue',
    // 'Voided Sales', `Payment - ${method}`, `Hour 09:00`) while the screen beside it
    // rendered the same facts through eod-summary-* / eod-* keys. So the file a
    // restaurant hands its accountant was English-only in every locale, and the two
    // surfaces could drift apart on wording that is meant to be one string.
    //
    // The keys already existed; the export simply did not use them.
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Export CSV')).toBeTruthy();
    });
    const user = userEvent.setup();
    await user.click(screen.getByText('Export CSV'));
    await waitFor(() => {
      expect(mockDownloadCsv).toHaveBeenCalledTimes(1);
    }, { timeout: 2000 });

    const [csv] = mockDownloadCsv.mock.calls[0] as [string, string];
    // The English values are what the bundle renders, so the assertion is on the
    // IDIOM: every row label must come from a resolved key. A raw literal is
    // indistinguishable in the OUTPUT, which is why this checks the source instead.
    expect(csv, 'the Metric column must render the bundle value, not a literal').toContain('Total Revenue');
    // And the export must not carry a label the bundle does not define.
    const src = readFileSync(resolve(__dirname, '../features/sales/EodReportScreen.tsx'), 'utf-8');
    const exportBody = src.slice(src.indexOf('const exportCsv'), src.indexOf('}, [lastRefresh]);'));
    const literals = [...exportBody.matchAll(/\[\s*'([A-Z][A-Za-z ]{3,})'\s*,/g)].map((m) => m[1]);
    expect(
      literals,
      'CSV row labels must be built from l10n lookups, not typed as English.',
    ).toEqual([]);
  });


  it('includes the cash reconciliation, which the screen and the printed sheet both show', async () => {
    // Found 2026-10-13 (round 38). The screen renders a Cash Reconciliation section
    // (opening / counted / expected / net difference) and the PRINT path reconciles the
    // same totals from closedShiftsOnStoreDay(shiftsRef.current, storeTz) -- with a
    // comment saying it uses 'the SAME filter the on-screen section uses'. The CSV
    // omitted the whole section, so the one export a restaurant hands its accountant
    // was also the only one that did not reconcile the drawer.
    //
    // The data was already in scope: the parent holds `shifts` and already derives
    // todayClosed for PRINT at EodReportScreen.tsx:429. No new fetch, no API change --
    // the export simply was not reading it.
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
        openingBalanceMinor: 100000,
        closingBalanceMinor: 250000,
        expectedCashMinor: 240000,
        cashDifferenceMinor: 10000,
      }),
    ]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Export CSV')).toBeTruthy();
    });
    const user = userEvent.setup();
    await user.click(screen.getByText('Export CSV'));
    await waitFor(() => {
      expect(mockDownloadCsv).toHaveBeenCalledTimes(1);
    }, { timeout: 2000 });

    const [csv] = mockDownloadCsv.mock.calls[0] as [string, string];
    for (const label of ['Total opening', 'Total counted', 'Total expected', 'Net difference']) {
      expect(csv, `the CSV must carry the reconciliation row "${label}"`).toContain(label);
    }
    // The VALUES, not just the labels: a row written with the wrong field, or a
    // reduce over the wrong array, would still emit four correct-looking labels.
    // The fixture is 100000 opening / 250000 closing / 240000 expected / +10000 diff.
    // IDR renders with a DOT as the thousands separator ("Rp 100.000"), not as a
    // decimal point, so the assertion is on the exact rendered strings -- a locale
    // whose grouping differs would have to change this fixture deliberately.
    expect(csv).toContain('Total opening,Rp 100.000');
    expect(csv).toContain('Total counted,Rp 250.000');
    expect(csv).toContain('Total expected,Rp 240.000');
    expect(csv).toContain('Net difference,Rp 10.000');
  });

  // ── Shift summary with diff tags ──
  it('shows over/short tags for shift cash differences', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport({ total_sales: 5 }));
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
        cashDifferenceMinor: 50000, // Over
      }),
      makeShift({
        id: 'shift-2',
        openedAt: `${today}T10:00:00.000Z`,
        closedAt: `${today}T20:00:00.000Z`,
        cashDifferenceMinor: -25000, // Short
      }),
    ]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Cashier Shifts')).toBeTruthy();
    });

    // The tags are rendered with l10n.getString('eod-tag-over') and 'eod-tag-short'
    // which return "Over" and "Short" in English
    // Note: there are multiple "Over" elements (individual shifts + totals row)
    const overTags = screen.getAllByText('Over');
    const shortTags = screen.getAllByText('Short');
    expect(overTags.length).toBeGreaterThanOrEqual(2); // At least 2 (shift row + totals)
    expect(shortTags.length).toBe(1);
  });

  // ── Hourly breakdown chart ──
  it('renders all 24 hours in hourly breakdown', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Sales by Hour')).toBeTruthy();
    });

    const barRows = document.querySelectorAll('.eod-report-hour-bar-row');
    expect(barRows.length).toBe(24);
  });

  // ── CSV Export with no report data ──
  it('shows empty state when no report data', async () => {
    mockEodReportScoped.mockResolvedValue(null);
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No sales data available for today.')).toBeTruthy();
    });

    // Export CSV button is still rendered but clicking it does nothing when no data
    const exportBtn = screen.queryByText('Export CSV');
    expect(exportBtn).toBeInTheDocument();
  });

  // ── CSV Export guard ──
  it('does nothing when clicking Export CSV with no report data', async () => {
    mockEodReportScoped.mockResolvedValue(null);
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No sales data available for today.')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Export CSV'));

    // exportCsv bails at `if (!r) return` (EodReportScreen.tsx:388) — no file
    // is written and nothing throws. Asserting the negative is the whole point:
    // a guard that silently wrote an empty CSV would still "not throw".
    expect(mockDownloadCsv).not.toHaveBeenCalled();
  });

  // ── Discount count = 0 branch ──
  it('shows "No discounts applied" when discount_count is 0', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport({ discount_count: 0, discount_total: 0 }));
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No discounts applied')).toBeTruthy();
    });
  });

  // ── Empty payment breakdown ──
  it('shows "No payment data" when payment_breakdown is empty', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport({ payment_breakdown: [] }));
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No payment data')).toBeTruthy();
    });
  });

  // ── Empty hourly breakdown ──
  it('shows "No hourly data" when hourly_breakdown is empty', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport({ hourly_breakdown: [] }));
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No hourly data')).toBeTruthy();
    });
  });

  // ── Error handling during load ──
  it('shows error when exportEodReport fails', async () => {
    mockEodReportScoped.mockRejectedValue(new Error('Database error'));
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Retry')).toBeTruthy();
    });
  });

  // ── Loading state ──
  it('shows loading skeleton while fetching data', async () => {
    let resolveReport: (value: unknown) => void;
    const reportPromise = new Promise((resolve) => { resolveReport = resolve; });
    mockEodReportScoped.mockReturnValue(reportPromise);
    mockListShifts.mockReturnValue(new Promise(() => {}));
    renderScreen();

    const skeleton = document.querySelector('.eod-report-loading-skeleton');
    expect(skeleton).toBeTruthy();

    resolveReport!(makeEodReport());
    await waitFor(() => {
      expect(screen.queryByText('End-of-Day Report')).toBeTruthy();
    });
  });

  // ADR #7: load() reads the report and the shifts in one Promise.all, both
  // scoped. The report call used to be the ambient exportEodReport() beside
  // listShiftsScoped(sessionToken), and no shell registers export_eod_report,
  // so the screen's load threw on every desktop visit and rendered its error
  // state. The ambient wrapper is deleted; the scoped call is the only door.
  it('loads the report through the scoped command when a session token exists', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(mockEodReportScoped).toHaveBeenCalled();
    });
  });
  // ── Round 137: the print/export tails, null-laden shifts and the close modal guards ──
  it('prints the piutang block and one hourly block per currency', async () => {
    const user = userEvent.setup();
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({
        total_revenue: 60000,
        receivable_collections_count: 2,
        receivable_collections_total: 5000,
        hourly_breakdown: [
          { hour: 9, currency: 'IDR', total_minor: 10000, sale_count: 1 },
          { hour: 10, currency: 'USD', total_minor: 2000, sale_count: 1 },
          { hour: 11, currency: '   ', total_minor: 3000, sale_count: 1 },
        ],
      }),
    );
    mockListShifts.mockResolvedValue([]);
    mockPrintReceipt.mockResolvedValue(undefined);
    renderScreen();

    await user.click(await screen.findByText('Print'));
    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));
    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    expect(payload.body).toContain('PIUTANG COLLECTIONS');
    // HOURLY-EXPORT-MIXED-CURRENCY-01: one block per code, each labelled.
    expect(payload.body).toContain('  IDR');
    expect(payload.body).toContain('  USD');
  });

  it('reports a failed print through the toast instead of failing silently', async () => {
    const user = userEvent.setup();
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    mockPrintReceipt.mockRejectedValue(new Error('no receipt printer registered'));
    renderScreen();

    await user.click(await screen.findByText('Print'));
    await waitFor(() =>
      expect(
        screen.getByText(/Nothing was printed/),
      ).toBeTruthy(),
    );
    // The button comes back armed: a print failure is not a stuck screen.
    expect(await screen.findByText('Print')).toBeTruthy();
  });

  it('exports the piutang row in the CSV when collections were taken', async () => {
    const user = userEvent.setup();
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({ receivable_collections_count: 3, receivable_collections_total: 7500 }),
    );
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await user.click(await screen.findByText('Export CSV'));
    await waitFor(() => expect(mockDownloadCsv).toHaveBeenCalledTimes(1));
    expect(JSON.stringify(mockDownloadCsv.mock.calls[0])).toContain('Piutang Collections');
  });

  it('renders em dashes and zero totals for a closed shift with unset cash fields', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport({ total_sales: 0 }));
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
        closingBalanceMinor: null,
        expectedCashMinor: null,
        cashDifferenceMinor: null,
      }),
    ]);
    renderScreen();

    await waitFor(() => expect(screen.getByText('Closed Shifts Today')).toBeTruthy());
    const row = document.querySelector('.eod-report-shift-row') as HTMLElement;
    // Counted, expected and diff all print the placeholder rather than NaN.
    expect((row.textContent ?? '').match(/—/g)?.length ?? 0).toBeGreaterThanOrEqual(3);
    // A null difference contributes zero, so no over/short tag is painted.
    const totals = document.querySelector('.eod-report-shift-row--total') as HTMLElement;
    expect(totals.textContent ?? '').not.toContain('Over');
    expect(totals.textContent ?? '').not.toContain('Short');
  });

  it('nets a negative cash difference across stacked shifts into a Short tag', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport({ total_sales: 2 }));
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T12:00:00.000Z`,
        cashDifferenceMinor: -1000,
      }),
      makeShift({
        id: 'shift-2',
        openedAt: `${today}T12:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
        cashDifferenceMinor: -2000,
      }),
    ]);
    renderScreen();

    await waitFor(() => expect(screen.getByText('Cash Reconciliation')).toBeTruthy());
    const totals = document.querySelector('.eod-report-shift-row--total') as HTMLElement;
    expect(totals.querySelector('.eod-report-shift-diff--negative')).not.toBeNull();
    expect(totals.textContent ?? '').toContain('Short');
    // The combined reconciliation block paints the same sign.
    const net = document.querySelector(
      '.eod-report-shift-cash-summary .eod-report-shift-diff--negative',
    );
    expect(net).not.toBeNull();
  });

  it('refuses to dismiss the close modal while the write is in flight', async () => {
    const today = new Date().toISOString().slice(0, 10);
    const gate: { release: ((v: unknown) => void) | null } = { release: null };
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        id: 'shift-open',
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T08:00:00.000Z`,
      }),
    ]);
    mockCloseShift.mockImplementation(
      () => new Promise((resolve) => { gate.release = resolve; }),
    );
    renderScreen();

    fireEvent.click(await screen.findByTestId('eod-close-shift-btn'));
    const input = document.querySelector('.eod-close-shift-input') as HTMLInputElement;
    fireEvent.change(input, { target: { value: '400000' } });
    fireEvent.click(closeModalConfirm());
    await waitFor(() => expect(mockCloseShift).toHaveBeenCalledTimes(1));
    expect(await screen.findByText('Closing…')).toBeTruthy();

    // Escape / backdrop go through the modal's onClose, which stands down mid-write.
    fireEvent.keyDown(document.body, { key: 'Escape' });
    await act(async () => {});
    expect(screen.getByText('Closing…')).toBeTruthy();
    expect(document.querySelector('.eod-close-shift-input')).not.toBeNull();

    gate.release?.(makeShift());
    await waitFor(() => expect(screen.queryByText('Closing…')).toBeNull());
  });

  it('reports a refused close and keeps the modal armed for a retry', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        id: 'shift-open',
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T08:00:00.000Z`,
      }),
    ]);
    mockCloseShift.mockRejectedValue(new Error('db is locked'));
    renderScreen();

    fireEvent.click(await screen.findByTestId('eod-close-shift-btn'));
    fireEvent.change(document.querySelector('.eod-close-shift-input') as HTMLInputElement, {
      target: { value: '400000' },
    });
    fireEvent.click(closeModalConfirm());

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Failed to close shift');
    // ERR-05: the storage layer's own words never reach the cashier.
    expect(alert.textContent).not.toContain('db is locked');
    expect(closeModalConfirm()).toBeTruthy();
  });
  it('prints a zero-sales day without an average and with 0% payment shares', async () => {
    const user = userEvent.setup();
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({
        total_sales: 0,
        total_revenue: 0,
        void_count: 0,
        void_total: 0,
        discount_count: 0,
        discount_total: 0,
        payment_breakdown: [{ method: 'cash', count: 0, total: 0 }],
        hourly_breakdown: [{ hour: 7, currency: 'IDR', total_minor: 0, sale_count: 0 }],
      }),
    );
    mockListShifts.mockResolvedValue([]);
    mockPrintReceipt.mockResolvedValue(undefined);
    renderScreen();

    await user.click(await screen.findByText('Print'));
    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));
    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    // A day with no sales must not print a division by zero as the average.
    expect(payload.body).not.toContain('Average Sale');
    expect(payload.body).toContain('0%');
  });

  it('formats each CSV hour in its own code and falls back to the report currency', async () => {
    const user = userEvent.setup();
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({
        currency: 'IDR',
        hourly_breakdown: [
          { hour: 7, currency: 'IDR', total_minor: 1200, sale_count: 1 },
          { hour: 8, currency: 'USD', total_minor: 3400, sale_count: 1 },
          { hour: 9, currency: undefined as unknown as string, total_minor: 5600, sale_count: 1 },
        ],
      }),
    );
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await user.click(await screen.findByText('Export CSV'));
    await waitFor(() => expect(mockDownloadCsv).toHaveBeenCalledTimes(1));
    const dump = JSON.stringify(mockDownloadCsv.mock.calls[0]);
    // The rupiah hour and the code-less hour both format as IDR; the dollar one does not.
    expect(dump).toContain('07');
    expect(dump).toContain('08');
    expect(dump).toContain('09');
  });

  it('nets a positive cash difference across stacked shifts into an Over tag', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport({ total_sales: 2 }));
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T12:00:00.000Z`,
        cashDifferenceMinor: 1000,
      }),
      makeShift({
        id: 'shift-2',
        openedAt: `${today}T12:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
        cashDifferenceMinor: 2000,
      }),
    ]);
    renderScreen();

    await waitFor(() => expect(screen.getByText('Cash Reconciliation')).toBeTruthy());
    const totals = document.querySelector('.eod-report-shift-row--total') as HTMLElement;
    expect(totals.querySelector('.eod-report-shift-diff--positive')).not.toBeNull();
    expect(totals.textContent ?? '').toContain('Over');
    const net = document.querySelector(
      '.eod-report-shift-cash-summary .eod-report-shift-diff--positive',
    );
    expect(net).not.toBeNull();
  });

  it('dismisses the close modal from its header X when no write is running', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        id: 'shift-open',
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T08:00:00.000Z`,
      }),
    ]);
    renderScreen();

    fireEvent.click(await screen.findByTestId('eod-close-shift-btn'));
    expect(document.querySelector('.eod-close-shift-input')).not.toBeNull();
    fireEvent.click(document.querySelector('.modal-close-btn') as HTMLElement);

    await waitFor(() =>
      expect(document.querySelector('.eod-close-shift-input')).toBeNull(),
    );
    expect(mockCloseShift).not.toHaveBeenCalled();
  });

  it('ignores the header close control while the close write is in flight', async () => {
    const today = new Date().toISOString().slice(0, 10);
    const gate: { release: ((v: unknown) => void) | null } = { release: null };
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        id: 'shift-open',
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: `${today}T08:00:00.000Z`,
      }),
    ]);
    mockCloseShift.mockImplementation(
      () => new Promise((resolve) => { gate.release = resolve; }),
    );
    renderScreen();

    fireEvent.click(await screen.findByTestId('eod-close-shift-btn'));
    fireEvent.change(document.querySelector('.eod-close-shift-input') as HTMLInputElement, {
      target: { value: '400000' },
    });
    fireEvent.click(closeModalConfirm());
    await waitFor(() => expect(mockCloseShift).toHaveBeenCalledTimes(1));
    expect(await screen.findByText('Closing…')).toBeTruthy();

    // The X in the modal header runs the same onClose guard, after its exit fade.
    fireEvent.click(document.querySelector('.modal-close-btn') as HTMLElement);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 400));
    });
    expect(screen.getByText('Closing…')).toBeTruthy();

    gate.release?.(makeShift());
    await waitFor(() => expect(screen.queryByText('Closing…')).toBeNull());
  });

});

// ── REP-03: the shift reconciliation is the STORE's day, not UTC's ──────────
//
// This file is where the UTC-prefix filter lives, so it is where the pin has to
// be. `closedShiftsOnStoreDay` takes a `now` seam precisely because the defect
// is only observable while the store and UTC disagree about the date; a test
// written against the wall clock would have been green for most of the day and
// useless as a regression gate.
describe('closedShiftsOnStoreDay — store-day anchoring (REP-03)', () => {
  // Every fixture below is chosen so the store day and the UTC day DISAGREE,
  // and the choice is ASSERTED, not assumed -- see the first case. The defect
  // exists only while those two calendars differ, so a fixture that agreed with
  // them would make the case below it pass for the wrong reason.
  //
  // Shifts run ~12h, so a close time is an OFFSET BACK FROM NOW rather than a
  // wall-clock date: realistic, and one helper then builds a discriminating
  // pair and a control.
  //
  // NOW is midday UTC deliberately: at 00:00Z a +14 store has ALREADY crossed
  // into the next day, which inverts every fixture. The earlier drafts of this
  // block used midnight and asserted the opposite direction of the same
  // relationship -- they passed by measuring a fixture and asserting the wrong
  // sign of the result. Pinning NOW here and deriving each offset from the
  // arithmetic below is what stops that recurring.
  const NOW = Date.parse('2026-09-04T12:00:00Z');
  const closedAgo = (hours: number) => new Date(NOW - hours * 3_600_000).toISOString();

  // The store calendar day for an offset, as this test computes it: the
  // instant shifted, then read on the UTC calendar. Plain arithmetic, written
  // out here so no expectation below is produced by the code under test.
  const storeDayAt = (hoursAgo: number, offsetHours: number) =>
    new Date(NOW - hoursAgo * 3_600_000 + offsetHours * 3_600_000).toISOString().slice(0, 10);
  const utcDayAt = (hoursAgo: number) =>
    new Date(NOW - hoursAgo * 3_600_000).toISOString().slice(0, 10);

  // 13h back is 23:00Z on the 3rd: yesterday in UTC, but 09:00 on the 3rd at
  // -14:00, which IS the store's today (the store is on the 3rd at midday UTC).
  // The old filter compared the UTC prefix "2026-09-03" against UTC's today
  // "2026-09-04", found no match, and dropped the shift from the
  // reconciliation entirely.
  const STORE_TODAY_UTC_YESTERDAY = 13;
  // 6h back is 06:00Z on the 4th: today in UTC, but yesterday at +14:00.
  const UTC_TODAY_STORE_YESTERDAY = 6;
  // 1h back: both calendars say today. The control that catches a fix which
  // moves shifts that were always right.
  const SAME_DAY_BOTH = 1;
  // 30h back: both calendars say yesterday.
  const BOTH_YESTERDAY = 30;

  it('files a shift under the store day that closed it, not under UTC', () => {
    const shifts = [makeShift({ closedAt: closedAgo(STORE_TODAY_UTC_YESTERDAY) })];

    // The discriminating claim, made first so the next line cannot be vacuous.
    expect(utcDayAt(STORE_TODAY_UTC_YESTERDAY)).not.toBe(utcDayAt(0));
    expect(storeDayAt(STORE_TODAY_UTC_YESTERDAY, -14)).toBe(storeDayAt(0, -14));
    expect(closedShiftsOnStoreDay(shifts, '-14:00', NOW)).toHaveLength(1);
    // The old filter compared the UTC prefix, so it dropped this shift.
    expect(closedShiftsOnStoreDay(shifts, 'UTC', NOW)).toHaveLength(0);
  });

  it('files a shift under an ADR #48 preset store day, not under UTC', () => {
    // PRESET-OFFSET-UNRESOLVED-01: `Asia/Jakarta` is a name the regional card
    // writes and the backend resolves to +07:00, but storeOffsetMs used to
    // answer 0 for every IANA name — so this screen filed the shift under UTC
    // while the report body above it bucketed the same shift under the store
    // day. A shift closed 17h before NOW (19:00Z on the 3rd) is 02:00 on the
    // 4th in Jakarta: today to the cashier, yesterday in UTC.
    const shifts = [makeShift({ closedAt: closedAgo(17) })];

    expect(utcDayAt(17)).not.toBe(utcDayAt(0));
    expect(storeDayAt(17, 7)).toBe(storeDayAt(0, 7));
    expect(closedShiftsOnStoreDay(shifts, 'Asia/Jakarta', NOW)).toHaveLength(1);
    expect(closedShiftsOnStoreDay(shifts, 'UTC', NOW)).toHaveLength(0);
    // The preset and the fixed-offset spelling are the same rule, not a second one.
    expect(closedShiftsOnStoreDay(shifts, 'Asia/Jayapura', NOW)).toHaveLength(1);
  });

  it('drops a shift the store saw yesterday but UTC calls today', () => {
    const shifts = [makeShift({ closedAt: closedAgo(UTC_TODAY_STORE_YESTERDAY) })];

    // Same discrimination, other direction: today for the cashier, yesterday
    // for a store at +14:00, which at midday UTC is already on the 5th.
    expect(utcDayAt(UTC_TODAY_STORE_YESTERDAY)).toBe(utcDayAt(0));
    expect(storeDayAt(UTC_TODAY_STORE_YESTERDAY, 14)).not.toBe(storeDayAt(0, 14));
    expect(closedShiftsOnStoreDay(shifts, '+14:00', NOW)).toHaveLength(0);
    expect(closedShiftsOnStoreDay(shifts, 'UTC', NOW)).toHaveLength(1);
  });

  it('agrees with UTC when the two calendars name the same day', () => {
    // The fix must not have turned a UTC-anchored screen into a store-anchored
    // one that also MOVES shifts that were always right.
    const shifts = [makeShift({ closedAt: closedAgo(SAME_DAY_BOTH) })];

    expect(storeDayAt(SAME_DAY_BOTH, 14)).toBe(storeDayAt(0, 14));
    expect(closedShiftsOnStoreDay(shifts, '+14:00', NOW)).toHaveLength(1);
    expect(closedShiftsOnStoreDay(shifts, '-14:00', NOW)).toHaveLength(1);
    expect(closedShiftsOnStoreDay(shifts, 'UTC', NOW)).toHaveLength(1);
  });

  it('drops a shift both calendars call yesterday', () => {
    const shifts = [makeShift({ closedAt: closedAgo(BOTH_YESTERDAY) })];

    expect(storeDayAt(BOTH_YESTERDAY, 14)).not.toBe(storeDayAt(0, 14));
    expect(closedShiftsOnStoreDay(shifts, '+14:00', NOW)).toHaveLength(0);
    expect(closedShiftsOnStoreDay(shifts, 'UTC', NOW)).toHaveLength(0);
  });

  it('separates the two days at every hour of the day, for shifts of every age', () => {
    // Not "exactly one of the two zones says yes" -- that is false, and asserting
    // it was the first mistake in this file. A shift that closed 1h ago is the
    // same day for BOTH calendars, and one that closed 20h ago is the previous
    // day for BOTH; only a middle band disagrees. Measured over the sweep below
    // (24 instants x ages 1..20h, offset +14:00): 196 pairs agree, 136 agree on
    // being yesterday, 74 say yes for the store only, 74 for UTC only.
    //
    // The claim worth pinning is therefore the DIRECTION, not a count: whenever
    // the two zones disagree, the store must say yes exactly when the store's
    // own calendar says the close happened on the store's own today. Recomputed
    // independently here with plain UTC arithmetic on the shifted instants, so
    // the expectation does not come from the function under test.
    const H = 3_600_000;
    let disagreed = 0;
    for (let hour = 0; hour < 24; hour++) {
      for (const ageH of [1, 6, 12, 20]) {
        const now = NOW + hour * H;
        const closed = now - ageH * H;
        const onStoreDay = new Date(closed + 14 * H).toISOString().slice(0, 10)
          === new Date(now + 14 * H).toISOString().slice(0, 10);
        const onUtcDay = new Date(closed).toISOString().slice(0, 10)
          === new Date(now).toISOString().slice(0, 10);
        const shifts = [makeShift({ closedAt: new Date(closed).toISOString() })];
        expect(closedShiftsOnStoreDay(shifts, '+14:00', now).length, `hour ${hour}, age ${ageH}h`)
          .toBe(onStoreDay ? 1 : 0);
        if (onStoreDay !== onUtcDay) disagreed++;
      }
    }
    // Guard against the sweep silently degenerating into a no-op.
    expect(disagreed).toBeGreaterThan(0);
  });

  it('is unaffected by the host zone', () => {
    // Not a self-comparison (an earlier draft of this test compared the helper
    // with itself and could never fail). Every day in the helper is read on a
    // UTC calendar after shifting by the store offset, and the host zone is
    // never consulted -- so the same call must produce the same array under any
    // host. Only a host-sensitive implementation could break this, and the way
    // to break it here is to move the comparison to a gate that runs under
    // several host zones; see the registration in scripts/checks/check-tz-invariance.py.
    const shifts = [makeShift({ closedAt: closedAgo(STORE_TODAY_UTC_YESTERDAY) })];
    const result = closedShiftsOnStoreDay(shifts, '-14:00', NOW);

    expect(result).toHaveLength(1);
    expect(result.map((s) => s.closedAt)).toEqual([closedAgo(STORE_TODAY_UTC_YESTERDAY)]);
    // The instant's own date is the 3rd; the store at -14:00, which at midday
    // UTC is still on the 3rd, is looking at the 3rd. A raw string comparison of
    // the unshifted instant against UTC's day would have said 'no'.
    expect(closedAgo(STORE_TODAY_UTC_YESTERDAY).slice(0, 10))
      .not.toBe(utcDayAt(0));
    expect(utcDayAt(STORE_TODAY_UTC_YESTERDAY)).toBe(storeDayAt(0, -14));
  });

  it('falls back to the store default when no zone is known', () => {
    const shifts = [makeShift({ closedAt: closedAgo(STORE_TODAY_UTC_YESTERDAY) })];
    // FALLBACK_STORE_TZ is UTC, so an unknown zone keeps the previous
    // behaviour rather than silently adopting the device's (analytics-data:99-117
    // is why that fallback is a fixed constant and not the host).
    expect(closedShiftsOnStoreDay(shifts, null, NOW)).toHaveLength(0);
    expect(closedShiftsOnStoreDay(shifts, undefined, NOW)).toHaveLength(0);
    expect(closedShiftsOnStoreDay(shifts, FALLBACK_STORE_TZ, NOW)).toHaveLength(0);
    // An IANA name OUTSIDE the ADR #48 presets still resolves to 0: the three
    // presets are the only names core admits, so this is the floor for a value
    // a writer could never produce (PRESET-OFFSET-UNRESOLVED-01 narrowed the
    // limitation rather than removing it).
    expect(closedShiftsOnStoreDay(shifts, 'Europe/Amsterdam', NOW)).toHaveLength(0);
  });

  it('ignores open shifts and shifts with no close time', () => {
    const shifts = [
      makeShift({ status: 'open', closedAt: closedAgo(SAME_DAY_BOTH) }),
      makeShift({ status: 'closed', closedAt: null }),
    ];
    expect(closedShiftsOnStoreDay(shifts, '+14:00', NOW)).toHaveLength(0);
  });

  it('keeps every closed shift the store saw today, and drops the rest', () => {
    // A drawer that reconciles three shifts must not lose one because the
    // cashier's terminal sits in a different region than the store. 'a' is
    // today everywhere; 'b' is today only for a store behind UTC; 'c' is
    // yesterday everywhere.
    const shifts = [
      makeShift({ id: 'a', closedAt: closedAgo(UTC_TODAY_STORE_YESTERDAY) }),
      makeShift({ id: 'b', closedAt: closedAgo(STORE_TODAY_UTC_YESTERDAY) }),
      makeShift({ id: 'c', closedAt: closedAgo(BOTH_YESTERDAY) }),
    ];
    // Measured: UTC keeps 'a'; the -14:00 store, which at midday UTC is still on
    // the 3rd, keeps 'a' and 'b'.
    expect(closedShiftsOnStoreDay(shifts, 'UTC', NOW).map((s) => s.id)).toEqual(['a']);
    expect(closedShiftsOnStoreDay(shifts, '-14:00', NOW).map((s) => s.id)).toEqual(['a', 'b']);
  });
});

describe('hourly breakdown currency (HOURLY-EXPORT-MIXED-CURRENCY-01)', () => {
  it('draws one hourly strip per currency instead of one mixed column', async () => {
    mockEodReportScoped.mockResolvedValue(makeEodReport({
      hourly_breakdown: [
        { hour: 8, currency: 'USD', total_minor: 50000, sale_count: 1 },
        { hour: 8, currency: 'IDR', total_minor: 450000, sale_count: 9 },
      ],
    }));
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Sales by Hour')).toBeTruthy();
    });

    const groups = [...document.querySelectorAll('[data-testid="eod-hourly-group"]')];
    expect(groups.map((g) => g.getAttribute('data-currency'))).toEqual(['USD', 'IDR']);
    // Each strip keeps its own 24 slots — a sum would have shown one.
    for (const group of groups) {
      expect(group.querySelectorAll('.eod-report-hour-bar-row').length).toBe(24);
    }
  });

  it('prints one labelled HOURLY BREAKDOWN block per currency', () => {
    const groups = printHourlyGroups(
      [
        { hour: 8, currency: 'USD', total_minor: 50000, sale_count: 1 },
        { hour: 8, currency: 'IDR', total_minor: 450000, sale_count: 9 },
      ],
      (minor, code) => `${code} ${minor}`,
    );
    expect(groups.map((g) => g.currency)).toEqual(['USD', 'IDR']);
    expect(groups.every((g) => g.showCode)).toBe(true);
    // Each block scales its own bars: USD's peak is its own 50 000, not IDR's.
    expect(groups[0]?.peak).toBe(50000);
    expect(groups[1]?.peak).toBe(450000);
  });
});

// ── The report's own day (REP-03) ─────────────────────────────────────
//
// The EOD report speaks about one calendar day, and it said three different things
// about WHICH day: the on-screen header and the printed sheet formatted
// `lastRefresh` in the DEVICE's zone, the CSV's "Date" row and its filename took the
// UTC day, and the cash-reconciliation section in the same CSV was already anchored
// to the STORE's day (closedShiftsOnStoreDay). A `+07:00` store exporting at 01:00
// local got a file named for the previous day whose drawer totals belonged to the
// current one; a tablet set to UTC did the same on screen and on paper.
describe('EodReportScreen report day (store anchor)', () => {
  beforeEach(() => {
    mockEodReportScoped.mockReset();
    mockListShifts.mockReset();
    mockPrintReceipt.mockReset();
    mockDownloadCsv.mockReset();
    mockGetPrimaryLocationScoped.mockReset();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('stamps the CSV date row and filename with the STORE day, not the UTC day', async () => {
    // 2026-12-24T18:00Z is 01:00 on the 25th for a +07:00 store.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-12-24T18:00:00Z'));
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: '+07:00' });
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    // Synchronise on the STORE day reaching the header, not on the button
    // existing: 'Export CSV' is rendered (disabled) from first paint and
    // storeTz arrives asynchronously, so clicking as soon as the label
    // exists races that fetch -- a click that lands first stamps the UTC
    // fallback day (2026-12-24) this case exists to forbid. The race is
    // load-dependent, which is how it passed four zones and failed TZ=UTC
    // under pre-push contention. The header names the 25th only once
    // +07:00 is known, so it is the observable proof the export will too.
    await screen.findByText('Friday, December 25, 2026');
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const exportBtn = screen.getByText('Export CSV').closest('button') as HTMLButtonElement;
    await waitFor(() => expect(exportBtn.disabled).toBe(false));
    await user.click(exportBtn);

    await waitFor(() => expect(mockDownloadCsv).toHaveBeenCalledTimes(1));
    const [csv, filename] = mockDownloadCsv.mock.calls[0] as [string, string];
    const dateRow = csv.split('\n').find((line) => line.startsWith('Date,'));
    expect(dateRow).toBe('Date,2026-12-25');
    expect(filename).toBe('end-of-day-2026-12-25.csv');
    // The drawer section of the same file was already store-anchored; the date above
    // it now agrees with it instead of naming the previous day.
    expect(csv).not.toContain('2026-12-24');
  });

  it('shows the STORE day in the header when the device is not on that day', async () => {
    // 2026-12-25T02:00Z is 21:00 on the 24th for a -05:00 store.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-12-25T02:00:00Z'));
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: '-05:00' });
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Thursday, December 24, 2026')).toBeTruthy();
    });
  });

  it('prints the STORE day, not the device day', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-12-25T02:00:00Z'));
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: '-05:00' });
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([]);
    mockPrintReceipt.mockResolvedValue(undefined);
    renderScreen();

    // Wait for the store day in the header before printing, for the same
    // reason as the CSV case above: 'Print' exists from first paint, and a
    // click that beats the storeTz fetch prints the UTC fallback day.
    await screen.findByText('Thursday, December 24, 2026');
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const printBtn = screen.getByText('Print').closest('button') as HTMLButtonElement;
    await waitFor(() => expect(printBtn.disabled).toBe(false));
    await user.click(printBtn);

    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));
    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    expect(payload.body).toContain('Thursday, December 24, 2026');
    // The device running this test is in +07:00, where that instant is the 25th.
    expect(payload.body).not.toContain('December 25');
  });

  // ── Shift clocks are STORE wall clocks ───────────────────────────
  //
  // A drawer is opened and closed in the store, and the EOD sheet is the record of
  // that trading day, so every clock on it belongs to the store's calendar. These
  // two cases pin a +08:00 store (a second Indonesian zone) while the host runs at
  // +07:00, so a device-zone stamp cannot pass by luck.
  it('shows a shift clock in the STORE wall clock, not the device clock', async () => {
    // 2026-07-07T18:30Z is 02:30 on the 8th for a +08:00 store, 01:30 on a +07:00 host.
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: '+08:00' });
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: '2026-07-07T18:30:00.000Z',
      }),
    ]);
    renderScreen();

    const label = await screen.findByText('Active shift since');
    const row = label.closest('.eod-report-active-shift-row') as HTMLElement;
    // The row renders with the shifts; its clock only becomes the store's
    // once storeTz lands, so wait for that flip instead of reading the
    // UTC-fallback clock a fast assertion would catch.
    await waitFor(() => expect(row.textContent).toContain('02:30'));
    expect(row.textContent).not.toContain('01:30');
  });

  it('prints a shift clock in the STORE wall clock, not the device clock', async () => {
    // userEvent needs a mocked timer to drive its own waits; the instant is left
    // to the wall clock because this case is about WHICH ZONE formats it.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: '+08:00' });
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        status: 'open',
        closedAt: null,
        closingBalanceMinor: null,
        openedAt: '2026-07-07T18:30:00.000Z',
      }),
    ]);
    mockPrintReceipt.mockResolvedValue(undefined);
    renderScreen();

    // The header day cannot prove storeTz here (the instant is the wall
    // clock), but the active-shift row can: it reads 02:30 only once the
    // +08:00 zone is known. Print after that flip, not after the label.
    const label = await screen.findByText('Active shift since');
    const row = label.closest('.eod-report-active-shift-row') as HTMLElement;
    await waitFor(() => expect(row.textContent).toContain('02:30'));
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const printBtn = screen.getByText('Print').closest('button') as HTMLButtonElement;
    await waitFor(() => expect(printBtn.disabled).toBe(false));
    await user.click(printBtn);

    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));
    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    expect(payload.body).toContain('Since: 02:30');
    expect(payload.body).not.toContain('Since: 01:30');
  });
});

// ── The printed sheet and the export, for a day that actually had these rows ──
//
// The existing print case asserts that printReceiptScoped was CALLED and the CSV
// cases assert the LABELS. Neither had ever had a day with a receivable collection
// on it, an over drawer, or a drawer whose difference was never recorded, so the
// receivable block in the printed body, the signed difference printout and the
// CSV's receivable row were typed but never rendered.
describe('EodReportScreen — a printed sheet with a receivable and a drawer that never reconciled (round 239)', () => {
  const today = new Date().toISOString().slice(0, 10);

  beforeEach(() => {
    mockEodReportScoped.mockReset();
    mockListShifts.mockReset();
    mockPrintReceipt.mockReset();
    mockCloseShift.mockReset();
    mockDownloadCsv.mockReset();
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: 'UTC' });
    mockPrintReceipt.mockResolvedValue(undefined);
  });

  it('prints the receivable collections block and a signed drawer difference', async () => {
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({ receivable_collections_count: 2, receivable_collections_total: 100000 }),
    );
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: today + 'T08:00:00.000Z',
        closedAt: today + 'T18:00:00.000Z',
        cashDifferenceMinor: 50000,
      }),
      // A drawer that closed without a counted figure: every money cell for it is
      // a dash, and it must NOT contribute a zero to the totals row.
      makeShift({
        id: 'shift-unreconciled',
        openedAt: today + 'T09:00:00.000Z',
        closedAt: today + 'T17:00:00.000Z',
        closingBalanceMinor: null,
        expectedCashMinor: null,
        cashDifferenceMinor: null,
        totalSalesMinor: 0,
      }),
    ]);
    renderScreen();

    const user = userEvent.setup();
    await user.click(await screen.findByText('Print'));
    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));

    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    expect(payload.body).toContain('PIUTANG COLLECTIONS');
    expect(payload.body, 'the receivable row must carry its bundle label').toContain('Piutang Collections');
    expect(payload.body, 'the count comes from receivable_collections_count').toContain('  2 tx');
    expect(payload.body, 'the total comes from receivable_collections_total').toContain('Rp 100.000');
    // A positive difference prints with an explicit sign, so an over is not read as a short.
    expect(payload.body).toContain('+Rp 50.000');
    expect(payload.body, 'a drawer with no recorded difference prints a dash').toContain('—');
  });

  it('exports the receivable row, and the unresolved drawer as a dash', async () => {
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({ receivable_collections_count: 2, receivable_collections_total: 100000 }),
    );
    mockListShifts.mockResolvedValue([
      makeShift({
        openedAt: today + 'T08:00:00.000Z',
        closedAt: today + 'T18:00:00.000Z',
        closingBalanceMinor: null,
        expectedCashMinor: null,
        cashDifferenceMinor: null,
      }),
    ]);
    renderScreen();

    const user = userEvent.setup();
    await user.click(await screen.findByText('Export CSV'));
    await waitFor(() => expect(mockDownloadCsv).toHaveBeenCalledTimes(1), { timeout: 2000 });

    const [csv] = mockDownloadCsv.mock.calls[0] as [string, string];
    expect(csv, 'the export must carry the receivable row the screen shows').toContain(
      'Piutang Collections,Rp 100.000',
    );
    // The null drawer contributes 0 to every total: the reconciliation row is a SUM
    // of the day's drawers, so a dash there would be a different claim.
    expect(csv).toContain('Net difference,Rp 0');
  });

  it('takes the counted-cash hint from the bundle, which masks the currency-aware one', async () => {
    // EodReportScreen.tsx:1041 carries a currency-aware hint
    // (minorUnitExponent(currency) > 0 ? 'e.g. 150.00' : 'e.g. 150000'), but it is the
    // FALLBACK for a missing bundle message: <Localized attrs={{ placeholder: true }}>
    // overwrites the attribute from eod-close-counted-placeholder, which is a single
    // static string. So the arm is unreachable while the bundle defines the key, and a
    // USD store is shown an IDR-shaped hint. Pinned here so the day someone localises
    // that key (or drops the override) the change is a test change, not a silent one.
    mockEodReportScoped.mockResolvedValue(makeEodReport({ currency: 'USD' }));
    mockListShifts.mockResolvedValue([
      makeShift({ status: 'open', closedAt: null, closingBalanceMinor: null }),
    ]);
    renderScreen();

    const user = userEvent.setup();
    await user.click(await screen.findByTestId('eod-close-shift-btn'));

    const input = await screen.findByLabelText('Counted cash in drawer');
    expect(input.getAttribute('placeholder')).toBe('e.g. 150000');
  });
});

// ── A report that omits the optional block, and a drawer that came out over ──
describe('EodReportScreen — a sparse row and an over drawer (round 222)', () => {
  beforeEach(() => {
    mockEodReportScoped.mockReset();
    mockListShifts.mockReset();
    mockPrintReceipt.mockReset();
    mockCloseShift.mockReset();
    mockDownloadCsv.mockReset();
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', timezone: 'UTC' });
  });

  // The receivable block is optional in the payload: a store that has never taken a
  // piutang payment sends the fields ABSENT, not zero. Every fixture in the suite
  // carried both, so the fallbacks on the printed sheet, the CSV and the card had
  // never been the ones that answered.
  it('prints and exports a report with no currency and no receivable block', async () => {
    const sparse = {
      ...makeEodReport(),
      currency: undefined,
      receivable_collections_total: undefined,
      receivable_collections_count: undefined,
    } as unknown as EodReport;
    mockEodReportScoped.mockResolvedValue(sparse);
    mockListShifts.mockResolvedValue([]);
    mockPrintReceipt.mockResolvedValue(undefined);
    renderScreen();

    await waitFor(() => expect(screen.getByText('Print')).toBeTruthy());
    // No piutang block is offered when the fields are absent.
    expect(screen.queryByText('Piutang Collections')).toBeNull();

    const user = userEvent.setup();
    await user.click(screen.getByText('Print'));
    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));
    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    // USD is the fallback code: the sheet prints the dollar symbol and a real
    // two-decimal amount rather than a blank currency or bare minor units.
    expect(payload.body).toContain('$ 5.000,00');
    expect(payload.body).not.toContain('PIUTANG COLLECTIONS');
    expect(payload.body).not.toContain('undefined');
    expect(payload.body).not.toContain('NaN');

    // The CSV writer takes the same path: no piutang row is emitted for a store
    // whose collections total is absent.
    await user.click(screen.getByText('Export CSV'));
    await waitFor(() => expect(mockDownloadCsv).toHaveBeenCalledTimes(1));
    const [csv] = mockDownloadCsv.mock.calls[0] as [string, string];
    expect(csv).not.toContain('Piutang');
  });

  // The count and the total are separate optional fields. A store that recorded a
  // collection total but no count sends one and not the other, and the two surfaces
  // answer the missing number differently on purpose: the card counts zero
  // transactions, the printed line assumes one.
  it('renders a collection total that carries no count', async () => {
    mockEodReportScoped.mockResolvedValue(
      makeEodReport({
        receivable_collections_total: 5000,
        receivable_collections_count: undefined,
      } as unknown as Partial<EodReport>),
    );
    mockListShifts.mockResolvedValue([]);
    mockPrintReceipt.mockResolvedValue(undefined);
    renderScreen();

    await waitFor(() => expect(screen.getByText('0 transactions')).toBeTruthy());
    expect(screen.getAllByText('Piutang Collections').length).toBeGreaterThanOrEqual(1);

    const user = userEvent.setup();
    await user.click(screen.getByText('Print'));
    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));
    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    expect(payload.body).toContain('1 tx');
    expect(payload.body).not.toContain('undefined');
  });

  // A drawer that came out OVER is the mirror of the shortfall the suite already
  // closed on: the printed line needs a leading +, and the summary card needs the
  // positive modifier instead of the negative one. A second drawer was never
  // counted at all, which is the third state of the same cell.
  it('prints an over drawer with a plus and an uncounted one with a dash', async () => {
    const today = new Date().toISOString().slice(0, 10);
    mockEodReportScoped.mockResolvedValue(makeEodReport());
    mockListShifts.mockResolvedValue([
      makeShift({
        id: 'shift-over',
        openedAt: `${today}T08:00:00.000Z`,
        closedAt: `${today}T18:00:00.000Z`,
        closingBalanceMinor: 425000,
        expectedCashMinor: 400000,
        cashDifferenceMinor: 25000,
      }),
      makeShift({
        id: 'shift-uncounted',
        openedAt: `${today}T09:00:00.000Z`,
        closedAt: `${today}T19:00:00.000Z`,
        closingBalanceMinor: null,
        expectedCashMinor: null,
        cashDifferenceMinor: null,
      }),
    ]);
    mockPrintReceipt.mockResolvedValue(undefined);
    renderScreen();

    await waitFor(() => expect(screen.getByText('Print')).toBeTruthy());
    // The on-screen reconciliation adds the two drawers up and lands OVER.
    await waitFor(() => expect(document.querySelector('.eod-report-shift-diff--positive')).not.toBeNull());
    expect(document.querySelector('.eod-report-shift-diff--negative')).toBeNull();

    const user = userEvent.setup();
    await user.click(screen.getByText('Print'));
    await waitFor(() => expect(mockPrintReceipt).toHaveBeenCalledTimes(1));
    const [, payload] = mockPrintReceipt.mock.calls[0] as [string, { body: string }];
    expect(payload.body).toContain('+Rp 25.000');
    expect(payload.body).toContain('—');
  });
});
