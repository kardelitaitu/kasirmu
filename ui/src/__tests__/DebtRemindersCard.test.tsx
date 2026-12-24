import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor, fireEvent } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { DebtRemindersCard } from '@/features/reports/DebtRemindersCard';
import type { Receivable } from '@/api/receivables';
import type { PayableDto } from '@/api/payables';

const mockListReceivablesScoped = vi.fn();
const mockListPayablesScoped = vi.fn();
const mockGetArAgingReportScoped = vi.fn();
const mockGetApAgingReportScoped = vi.fn();
const mockDownloadCsv = vi.fn();
const mockGetPrimaryLocationScoped = vi.fn();

vi.mock('@/api/receivables', () => ({
  listReceivablesScoped: (...args: unknown[]) => mockListReceivablesScoped(...args),
  getArAgingReportScoped: (...args: unknown[]) => mockGetArAgingReportScoped(...args),
}));

vi.mock('@/api/payables', () => ({
  listPayablesScoped: (...args: unknown[]) => mockListPayablesScoped(...args),
  getApAgingReportScoped: (...args: unknown[]) => mockGetApAgingReportScoped(...args),
}));

vi.mock('@/features/reports/csv', () => ({
  buildCsv: vi.fn((headers, rows) => JSON.stringify({ headers, rows })),
  downloadCsv: (...args: unknown[]) => mockDownloadCsv(...args),
}));

// Defaults to desktop. The AP-aging export is desktop-only: its command is
// registered by apps/desktop-tauri alone, so the card withholds the control on
// the tablet rather than offering one that cannot work.
const shell = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  isDesktopShell: () => !shell.tablet,
  getShellKind: () => (shell.tablet ? 'tablet' : 'desktop'),
  setShellKind: () => {},
}));

// The card anchors its due-soon window to the STORE's calendar day (REP-03), so it
// reads the primary store's timezone the same way the analytics tiles do.
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'test-token' }),
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, className }: Record<string, unknown>) => (
    <div className={className as string} data-testid="card-mock">
      {children as React.ReactNode}
    </div>
  ),
}));

const ftlContent = `
dashboard-debt-reminders = Debt & Credit Reminders
dashboard-debt-ok = All credit & bills are up to date.
dashboard-debt-ok-credit-only = All customer credit is up to date.
dashboard-debt-panel-ok = Up to date
dashboard-payables-tablet-unavailable = Vendor bills are managed in the desktop app.
dashboard-receivables-title = Customer Receivables (Piutang)
dashboard-payables-title = Vendor Bills (Hutang)
dashboard-overdue-count = { $count } overdue
dashboard-due-soon-count = { $count } due soon
dashboard-outstanding = Outstanding: { $amount }
dashboard-view-customers = View Customers
dashboard-view-vendor-bills = View Vendor Bills
dashboard-export-ar-aging = Export AR Aging
dashboard-export-ap-aging = Export AP Aging
`;

const resource = new FluentResource(ftlContent);
const bundle = new FluentBundle('en');
bundle.addResource(resource);
const l10n = new ReactLocalization([bundle]);

function renderCard(token = 'test-token', currency = 'IDR') {
  return render(
    <LocalizationProvider l10n={l10n}>
      <DebtRemindersCard sessionToken={token} currency={currency} />
    </LocalizationProvider>,
  );
}

describe('DebtRemindersCard', () => {
  beforeEach(() => {
    mockListReceivablesScoped.mockReset();
    mockListPayablesScoped.mockReset();
    mockGetArAgingReportScoped.mockReset();
    mockGetApAgingReportScoped.mockReset();
    mockDownloadCsv.mockReset();
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', name: 'Store', timezone: 'UTC' });
    shell.tablet = false;
  });

  it('renders all healthy state when receivables and payables have no overdue or due soon', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('Debt & Credit Reminders')).toBeTruthy();
      expect(screen.getByText('All credit & bills are up to date.')).toBeTruthy();
    });
  });

  it('does NOT claim "Up to date" when a debt read failed', async () => {
    // `allSettled` exists so one failure cannot take the other down — but the failure
    // used to be dropped, leaving the array at [] and the card showing the affirmative
    // all-clear badge. A merchant with overdue invoices was told their debtors settled.
    mockListReceivablesScoped.mockRejectedValue(new Error('ipc down'));
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText(/Could not load receivables/i)).toBeTruthy();
    });
    // The receivables panel must not claim the all-clear. (The PAYABLES panel legitimately
    // still shows it — that read answered.) Scope the assertion to the receivables block.
    const recBlock = screen.getByText('Customer Receivables (Piutang)').closest('.dashboard-debt-panel');
    expect(recBlock?.textContent).not.toContain('Up to date');
  });

  it('does NOT claim the payables panel is Up to date when that read failed', async () => {
    // The mirror of the receivables case: the two reads fail independently, so each side
    // needs its own guard. A failed payables read left the array at [] and the panel
    // rendered the affirmative all-clear over bills that may well be overdue.
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockRejectedValue(new Error('ipc down'));

    renderCard();

    await waitFor(() => {
      expect(screen.getByText(/Could not load payables/i)).toBeTruthy();
    });
    const payBlock = screen.getByText('Vendor Bills (Hutang)').closest('.dashboard-debt-panel');
    expect(payBlock?.textContent).not.toContain('Up to date');
  });

  it('renders overdue and due-soon customer receivables with outstanding amount', async () => {
    const tomorrow = new Date(Date.now() + 86400000).toISOString().slice(0, 10);

    const recs: Partial<Receivable>[] = [
      {
        id: 'rec-1',
        status: 'open',
        isOverdue: true,
        dueDate: '2026-01-01',
        balance: { minor_units: 50000, currency: 'IDR' },
      },
      {
        id: 'rec-2',
        status: 'partial',
        isOverdue: false,
        dueDate: tomorrow,
        balance: { minor_units: 25000, currency: 'IDR' },
      },
    ];

    mockListReceivablesScoped.mockResolvedValue(recs);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText(/1.*overdue/)).toBeTruthy();
      expect(screen.getByText(/1.*due soon/)).toBeTruthy();
      expect(screen.getByText(/75\.000/)).toBeTruthy();
    });
  });

  it('renders overdue vendor payables with outstanding amount and handles navigation', async () => {
    const pays: Partial<PayableDto>[] = [
      {
        id: 'pay-1',
        status: 'open',
        is_overdue: true,
        due_date: '2026-01-01',
        balance: { minor_units: 200000, currency: 'IDR' },
      },
    ];

    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue(pays);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText(/1.*overdue/)).toBeTruthy();
      expect(screen.getByText(/200\.000/)).toBeTruthy();
    });

    const btn = screen.getByText('View Vendor Bills');
    fireEvent.click(btn);
    expect(window.location.hash).toBe('#vendor-bills');
  });

  it('navigates to customers screen when View Customers clicked', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('View Customers')).toBeTruthy();
    });

    const btn = screen.getByText('View Customers');
    fireEvent.click(btn);
    expect(window.location.hash).toBe('#customers');
  });

  it('exports AR aging report when Export AR Aging clicked', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);
    mockGetArAgingReportScoped.mockResolvedValue({
      asOfDate: '2026-10-21',
      summary: [
        {
          currency: 'IDR',
          currentMinor: 100000,
          days3160Minor: 50000,
          days6190Minor: 0,
          daysOver90Minor: 0,
          totalOutstandingMinor: 150000,
        },
      ],
      customers: [
        {
          customerId: 'cust-1',
          customerName: 'Budi Santoso',
          customerPhone: '08123456789',
          currency: 'IDR',
          currentMinor: 100000,
          days3160Minor: 50000,
          days6190Minor: 0,
          daysOver90Minor: 0,
          totalMinor: 150000,
          openCount: 2,
        },
      ],
    });

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('Export AR Aging')).toBeTruthy();
    });

    const btn = screen.getByText('Export AR Aging');
    fireEvent.click(btn);

    await waitFor(() => {
      expect(mockGetArAgingReportScoped).toHaveBeenCalledWith('test-token');
      expect(mockDownloadCsv).toHaveBeenCalledWith(
        expect.any(String),
        'ar-aging-report-2026-10-21.csv',
      );
    });
  });

  it('shows a visible failure when the AR aging export is rejected', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);
    mockGetArAgingReportScoped.mockRejectedValue(new Error('command not registered'));

    renderCard();

    const btn = await screen.findByText('Export AR Aging');
    fireEvent.click(btn);

    // The whole point of the fix: a rejected export must NOT be silent. Before this,
    // both handlers caught the error into console.error only, so a merchant on a shell
    // that does not register the command saw a dead button and no explanation.
    await waitFor(() => {
      expect(screen.getByTestId('ar-aging-export-failed')).toBeTruthy();
    });
  });

  it('shows a visible failure when the AP aging export is rejected', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);
    mockGetApAgingReportScoped.mockRejectedValue(new Error('command not registered'));

    renderCard();

    const btn = await screen.findByText('Export AP Aging');
    fireEvent.click(btn);

    await waitFor(() => {
      expect(screen.getByTestId('ap-aging-export-failed')).toBeTruthy();
    });
  });

  it('clears the export failure once a later export succeeds', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);
    mockGetApAgingReportScoped
      .mockRejectedValueOnce(new Error('transient'))
      .mockResolvedValueOnce({
        asOfDate: '2026-10-21',
        summary: [

          {

            currency: 'IDR',

            currentMinor: 200000,

            days3160Minor: 0,

            days6190Minor: 0,

            daysOver90Minor: 0,

            totalOutstandingMinor: 200000,

          },

        ],
        vendors: [
          {
            vendorName: 'CV Sumber Makmur',

            currency: 'IDR',
            currentMinor: 200000,
            days3160Minor: 0,
            days6190Minor: 0,
            daysOver90Minor: 0,
            totalMinor: 200000,
            openCount: 1,
          },
        ],
      });

    renderCard();

    const btn = await screen.findByText('Export AP Aging');
    fireEvent.click(btn);
    await waitFor(() => {
      expect(screen.getByTestId('ap-aging-export-failed')).toBeTruthy();
    });

    fireEvent.click(btn);
    await waitFor(() => {
      expect(screen.queryByTestId('ap-aging-export-failed')).toBeNull();
      expect(mockDownloadCsv).toHaveBeenCalledWith(
        expect.any(String),
        'ap-aging-report-2026-10-21.csv',
      );
    });
  });

  it('exports AP aging report when Export AP Aging clicked', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);
    mockGetApAgingReportScoped.mockResolvedValue({
      asOfDate: '2026-10-21',
      summary: [

        {

          currency: 'IDR',

          currentMinor: 200000,

          days3160Minor: 0,

          days6190Minor: 0,

          daysOver90Minor: 0,

          totalOutstandingMinor: 200000,

        },

      ],
      vendors: [
        {
          vendorName: 'CV Sumber Makmur',

          currency: 'IDR',
          currentMinor: 200000,
          days3160Minor: 0,
          days6190Minor: 0,
          daysOver90Minor: 0,
          totalMinor: 200000,
          openCount: 1,
        },
      ],
    });

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('Export AP Aging')).toBeTruthy();
    });

    const btn = screen.getByText('Export AP Aging');
    fireEvent.click(btn);

    await waitFor(() => {
      expect(mockGetApAgingReportScoped).toHaveBeenCalledWith('test-token');
      expect(mockDownloadCsv).toHaveBeenCalledWith(
        expect.any(String),
        'ap-aging-report-2026-10-21.csv',
      );
    });
  });


  it('withholds the AP-aging export on the tablet, where its command is unregistered', async () => {
    // Measured 2026-10-25: get_ap_aging_report_scoped is registered by
    // apps/desktop-tauri/src/lib.rs:1879 AS OF 697192c46 and there is no tablet twin,
    // while the
    // dashboard IS reachable on the tablet (reports:view). The button used to render
    // unconditionally and fail on click, surfacing only an 'export failed' badge.
    // The AR half still works there, so only this control is withheld.
    shell.tablet = true;
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('Debt & Credit Reminders')).toBeTruthy();
    });
    expect(screen.queryByText('Export AP Aging')).toBeNull();
    // The control that DOES work on the tablet stays, so this case cannot pass by
    // the card having failed to render at all.
    expect(screen.getByText('Export AR Aging')).toBeTruthy();
  });

  it('withholds the vendor-bill all-clear on the tablet, where the payables read never runs', async () => {
    // Payables is a desktop-only command module, so `loadDebts` skips the read on a
    // tablet and leaves `payables` at []. The panel then rendered
    // "Outstanding: <currency> 0.00" and the affirmative "Up to date" over bills that
    // were never asked for -- the same false-affirmation class this card already
    // refuses for a FAILED receivables read, except here the arm was never tried.
    shell.tablet = true;
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([
      { id: 'pay-1', status: 'open', is_overdue: true, due_date: '2026-01-01', balance: { minor_units: 200000, currency: 'IDR' } },
    ] as Partial<PayableDto>[]);

    renderCard();

    const payBlock = await waitFor(() => {
      const panel = screen.getByText('Vendor Bills (Hutang)').closest('.dashboard-debt-panel');
      expect(panel).toBeTruthy();
      return panel as HTMLElement;
    });
    // The read must not even be attempted on this shell.
    expect(mockListPayablesScoped).not.toHaveBeenCalled();
    // ...and the panel must not speak for it: no zero total, no all-clear.
    expect(payBlock.textContent).not.toContain('Up to date');
    expect(payBlock.textContent).not.toContain('Outstanding');
    expect(screen.getByTestId('payables-tablet-unavailable')).toBeTruthy();
  });

  it('does not tell a tablet merchant that bills are up to date in the header badge', async () => {
    // The badge reads "All credit & bills are up to date." -- the bills half is
    // unknown on a shell that never read them, and the receivables panel already
    // states its own half, so the claim narrows to credit there.
    shell.tablet = true;
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('Debt & Credit Reminders')).toBeTruthy();
    });
    expect(screen.queryByText('All credit & bills are up to date.')).toBeNull();
    expect(screen.getByText('All customer credit is up to date.')).toBeTruthy();
  });

  it('does not offer a door to a screen the tablet withdraws', async () => {
    // The vendor-bills ROUTE still mounts VendorBillsScreen, and on a tablet that
    // component renders VendorBillsTabletNotice instead of the screen. This panel kept
    // an unconditional "View Vendor Bills" button, so the tablet advertised a
    // destination that answers "Vendor bills need the desktop" -- the same class as a
    // control whose command is unregistered, one step further out: the affordance now
    // leads to a refusal rather than failing on click.
    shell.tablet = true;
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('Debt & Credit Reminders')).toBeTruthy();
    });
    expect(screen.queryByText('View Vendor Bills')).toBeNull();
    // The customer-receivables screen is NOT withdrawn on the tablet, so its door stays --
    // this case cannot pass by the card having dropped its action row.
    expect(screen.getByText('View Customers')).toBeTruthy();
  });

  it('keeps the vendor-bills door on the desktop, where the screen opens', async () => {
    mockListReceivablesScoped.mockResolvedValue([]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText('Debt & Credit Reminders')).toBeTruthy();
    });
    expect(screen.getByText('View Vendor Bills')).toBeTruthy();
  });
});

describe('DebtRemindersCard outstanding totals', () => {
  beforeEach(() => {
    mockListReceivablesScoped.mockReset();
    mockListPayablesScoped.mockReset();
    mockGetArAgingReportScoped.mockReset();
    mockGetApAgingReportScoped.mockReset();
    mockDownloadCsv.mockReset();
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', name: 'Store', timezone: 'UTC' });
    shell.tablet = false;
  });

  it('shows one outstanding total per currency instead of one mixed figure', async () => {
    // Each receivable carries its own balance currency, so a single reduce over
    // `minor_units` and a workspace-code format printed IDR 100 000 + USD 5 000
    // as one "Rp 105.000" of outstanding debt. Reverting the render to that
    // reduce is what makes the `not.toMatch` below fail.
    mockListReceivablesScoped.mockResolvedValue([
      { id: 'rec-1', status: 'open', isOverdue: true, dueDate: '2026-01-01', balance: { minor_units: 100_000, currency: 'IDR' } },
      { id: 'rec-2', status: 'open', isOverdue: false, dueDate: '2027-01-01', balance: { minor_units: 5_000, currency: 'USD' } },
    ] as Partial<Receivable>[]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    const block = await waitFor(() => {
      const panel = screen.getByText('Customer Receivables (Piutang)').closest('.dashboard-debt-panel');
      expect(panel).toBeTruthy();
      return panel as HTMLElement;
    });
    const text = block.textContent ?? '';
    expect(text).toContain('Rp');
    expect(text).toContain('$');
    expect(text).not.toMatch(/105[.,]000/);
  });
});

// ── Due-soon window anchored to the STORE's calendar day (REP-03) ────────────
//
// The card filtered `dueDate >= todayStr && <= threeDaysFromNow` with BOTH bounds
// read from `new Date().toISOString().slice(0, 10)` -- the UTC day. For a store that
// has already crossed midnight the window ends a day early, and for a store behind
// UTC it starts a day late. ui/src/hooks/useStoreTimezone.ts:11-17 documents this
// exact defect class; the analytics tiles were moved to isoToday/isoDaysAgo, and this
// card was the one dashboard surface still on the UTC day.
describe('DebtRemindersCard due-soon window (store-day anchor)', () => {
  beforeEach(() => {
    mockListReceivablesScoped.mockReset();
    mockListPayablesScoped.mockReset();
    mockGetPrimaryLocationScoped.mockReset();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', name: 'Store', timezone: 'UTC' });
    shell.tablet = false;
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  /** Store calendar day for an instant and a fixed UTC offset, computed independently. */
  const storeDay = (instantIso: string, offsetHours: number): string =>
    new Date(Date.parse(instantIso) + offsetHours * 3_600_000).toISOString().slice(0, 10);
  const plusDays = (isoDay: string, days: number): string =>
    new Date(Date.parse(`${isoDay}T00:00:00Z`) + days * 86_400_000).toISOString().slice(0, 10);

  it('counts a bill due on the third day for a store that is already past UTC midnight', async () => {
    // 18:00Z is 01:00 the NEXT day in +07:00, so the store's today is 2026-12-25 while
    // the UTC day is still 2026-12-24. Window [25..28]: 27 and 28 are due soon, 29 is not.
    const instant = '2026-12-24T18:00:00Z';
    // Fake timers shift BOTH Date.now() and the no-argument Date(), so the pre-fix
    // UTC read moves with the fixture instead of tracking the host clock (which made
    // this case pass vacuously on a host whose day happened to match).
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date(instant));
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', name: 'Store', timezone: '+07:00' });

    const today = storeDay(instant, 7);
    expect(today).toBe('2026-12-25');

    mockListReceivablesScoped.mockResolvedValue([
      { id: 'r-2', status: 'open', isOverdue: false, dueDate: plusDays(today, 2), balance: { minor_units: 1000, currency: 'IDR' } },
      { id: 'r-3', status: 'open', isOverdue: false, dueDate: plusDays(today, 3), balance: { minor_units: 2000, currency: 'IDR' } },
      { id: 'r-4', status: 'open', isOverdue: false, dueDate: plusDays(today, 4), balance: { minor_units: 4000, currency: 'IDR' } },
    ] as Partial<Receivable>[]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      // Fluent wraps the number in bidi-isolation marks, so let .* span them.
      expect(screen.getByText(/2.*due soon/)).toBeTruthy();
    });
    // The fourth day is outside the window either way; this keeps the assertion from
    // passing on a window that simply widened.
    expect(screen.queryByText(/3.*due soon/)).toBeNull();
  });

  it('counts a bill due TODAY for a store that is still on the previous UTC day', async () => {
    // 02:00Z is 21:00 the PREVIOUS day in -05:00, so the store's today is 2026-12-24
    // while the UTC day has already rolled to 2026-12-25. A bill due today is neither
    // overdue nor, under the UTC window, due soon: it vanished from both badges.
    const instant = '2026-12-25T02:00:00Z';
    // Fake timers shift BOTH Date.now() and the no-argument Date(), so the pre-fix
    // UTC read moves with the fixture instead of tracking the host clock (which made
    // this case pass vacuously on a host whose day happened to match).
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date(instant));
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-1', name: 'Store', timezone: '-05:00' });

    const today = storeDay(instant, -5);
    expect(today).toBe('2026-12-24');

    mockListReceivablesScoped.mockResolvedValue([
      { id: 'r-1', status: 'open', isOverdue: false, dueDate: today, balance: { minor_units: 5000, currency: 'IDR' } },
      { id: 'r-2', status: 'open', isOverdue: false, dueDate: '2027-01-15', balance: { minor_units: 9000, currency: 'IDR' } },
    ] as Partial<Receivable>[]);
    mockListPayablesScoped.mockResolvedValue([]);

    renderCard();

    await waitFor(() => {
      expect(screen.getByText(/1.*due soon/)).toBeTruthy();
    });
  });
});

