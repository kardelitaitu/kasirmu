import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, fireEvent, act } from '@testing-library/react';
import { ToastProvider } from '@/components/Toast';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import InventoryReportScreen from '@/features/reports/InventoryReportScreen';
import { HARNESS_SESSION_TOKEN } from '@/__tests__/test-utils/harnessDefaults';
import { useAdminGate } from '@/contexts/SubscriptionContext';
import {
  assertCaseDiscriminates,
  discriminatingStoreZone,
  expectedStoreDay,
} from '@/__tests__/test-utils/storeZoneCase';

// ── shared.ftl keys used by this component ─────────────────────────────
const sharedFtl = `
print = Print
`;

// ── inventory.ftl keys used by this component ──────────────────────────
const inventoryFtl = `
inv-report-title = Inventory Report
inv-report-threshold = Threshold
inv-report-export-csv = Export CSV
inv-report-sku = SKU
inv-report-product = Product
inv-report-current-stock = Stock
inv-report-loading-aria = Loading inventory report
inv-report-region-aria = Inventory Report
inv-report-threshold-aria = Low stock threshold
inv-report-print-aria = Print report
inv-report-export-aria = Export to CSV
inv-report-csv-header-sku = SKU
inv-report-csv-header-product = Product
inv-report-csv-header-stock = Current Stock
inv-report-csv-header-threshold = Threshold
inv-report-csv-header-unit-price = Unit Price
inv-report-csv-header-unit-cost = Unit Cost
inv-report-csv-header-unit-margin = Unit Margin
inv-report-csv-header-margin = Margin
inv-report-csv-header-stock-value = Stock Value
inv-report-no-results = No results found
inventory-report-error-load = Failed to load the inventory report. Please try again.
payment-toast-print-failed = Nothing was printed — check that a printer is set up and reachable
admin-locked-title = Administrative features locked
admin-locked-message = Verify your subscription to use this screen.
`;

// ── mock API functions ─────────────────────────────────────────────────
const mockGetLowStockAlerts = vi.fn();
const mockPrintSalesReceipt = vi.fn();

vi.mock('@/api/reports', () => ({
  getLowStockAlerts: (...args: unknown[]) => mockGetLowStockAlerts(...args),
}));

vi.mock('@/api/sales', () => ({
  printSalesReceipt: (...args: unknown[]) => mockPrintSalesReceipt(...args),
}));

// useStoreTimezone reads the primary store's REP-03 anchor through this module.
const mockGetPrimaryLocationScoped = vi.fn();

vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, className, shadow }: Record<string, unknown>) => (
    <div className={className as string} data-shadow={shadow as string}>{children as React.ReactNode}</div>
  ),
}));

vi.mock('@/components/Button', () => ({
  Button: ({ children, onClick, variant, ...props }: Record<string, unknown>) => (
    <button
      onClick={onClick as () => void}
      className={`btn btn--${variant as string || 'primary'}`}
      {...props}
    >
      {children as React.ReactNode}
    </button>
  ),
}));

vi.mock('@/features/reports/InventoryReportScreen.css', () => ({}));

// ── helpers ────────────────────────────────────────────────────────────
const bundle = new FluentBundle('en');
bundle.addResource(new FluentResource(sharedFtl));
bundle.addResource(new FluentResource(inventoryFtl));
const l10n = new ReactLocalization([bundle]);

function buildSampleAlert(overrides: Partial<{
  product_id: string;
  sku: string;
  name: string;
  current_qty: number;
  threshold: number;
  currency: string;
  price_minor: number;
  cost_minor: number;
}> = {}) {
  return {
    product_id: overrides.product_id ?? 'prod-1',
    sku: overrides.sku ?? 'SKU001',
    name: overrides.name ?? 'Test Product',
    current_qty: overrides.current_qty ?? 5,
    threshold: overrides.threshold ?? 10,
    currency: overrides.currency ?? 'USD',
    price_minor: overrides.price_minor ?? 1500,
    cost_minor: overrides.cost_minor ?? 900,
  };
}

function renderScreen() {
  return render(
    <LocalizationProvider l10n={l10n}>
      {/* The report's print button now reports a failed print through the toast
          context, so the screen has to render under a ToastProvider. */}
      <ToastProvider>
        <InventoryReportScreen />
      </ToastProvider>
    </LocalizationProvider>,
  );
}

// ── tests ──────────────────────────────────────────────────────────────
describe('InventoryReportScreen', () => {
  beforeEach(() => {
    // Default: never resolves (loading state)
    mockGetLowStockAlerts.mockImplementation(() => new Promise(() => {}));
    mockPrintSalesReceipt.mockResolvedValue(undefined);
    // No timezone -> the UTC fallback, so the pre-existing assertions keep their
    // meaning. The export/print stamping tests override this with a zone whose
    // calendar day provably differs from UTC right now.
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
  });

  // ── Loading state ──────────────────────────────────────────────────
  it('shows loading skeleton initially', () => {
    renderScreen();
    const skeleton = document.querySelector('.inventory-report-loading-skeleton');
    expect(skeleton).toBeTruthy();
    expect(skeleton?.getAttribute('aria-hidden')).toBe('true');
  });

  // ── Error state ────────────────────────────────────────────────────
  it('shows the localized error and never the raw rejection', async () => {
    mockGetLowStockAlerts.mockRejectedValue(new Error('Network error'));
    renderScreen();
    await waitFor(() => {
      expect(
        screen.getByText('Failed to load the inventory report. Please try again.'),
      ).toBeTruthy();
    });
    expect(screen.queryByText('Network error')).toBeNull();
  });

  // The error banner and the empty state used to render TOGETHER: the catch set
  // `error` but left `items` at [], so a failed read printed "No results found"
  // right under the banner — one element saying it broke, another saying the
  // answer is zero. And nothing ever cleared `error`, so the banner outlived a
  // later successful read.
  it('does not claim "No results found" when the read failed', async () => {
    mockGetLowStockAlerts.mockRejectedValue(new Error('Network error'));
    renderScreen();
    await waitFor(() => {
      expect(
        screen.getByText('Failed to load the inventory report. Please try again.'),
      ).toBeTruthy();
    });
    expect(screen.queryByText('No results found')).toBeNull();
  });

  // `error` was never cleared, so one failed read stuck the banner on the report
  // for the rest of the mount — even after the threshold changed and the next
  // read succeeded. Drive a REAL re-read through the threshold input; a fresh
  // mount would reset the state and prove nothing.
  it('clears the error once a later read succeeds', async () => {
    // The describe-level beforeEach installs a never-resolving default, so the
    // once/rejected pair below has to REPLACE that implementation, not queue
    // behind it -- otherwise the first read never settles at all.
    mockGetLowStockAlerts.mockReset();
    mockGetLowStockAlerts.mockRejectedValueOnce(new Error('Network error'));
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      expect(document.querySelector('.inventory-report-error')).not.toBeNull();
    });

    fireEvent.change(document.getElementById('threshold-input') as HTMLInputElement, {
      target: { value: '5' },
    });

    // The re-read must SETTLE before the assertion below is meaningful — a bare
    // waitFor here once passed before the first read had even resolved.
    await waitFor(() => {
      expect(mockGetLowStockAlerts).toHaveBeenCalledTimes(2);
    });
    await waitFor(() => {
      // The re-read happened and succeeded, so the banner must be gone.
      expect(mockGetLowStockAlerts).toHaveBeenCalledTimes(2);
      expect(document.querySelector('.inventory-report-error')).toBeNull();
    });
  });

  // ── Empty state ────────────────────────────────────────────────────
  it('shows "No results found" when no items', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('No results found')).toBeTruthy();
    });
  });

  // ── Title & headers ────────────────────────────────────────────────
  it('renders the title "Inventory Report"', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Inventory Report')).toBeTruthy();
    });
  });

  it('renders table headers: SKU, Product, Stock', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('SKU')).toBeTruthy();
      expect(screen.getByText('Product')).toBeTruthy();
      expect(screen.getByText('Stock')).toBeTruthy();
    });
  });

  // ── Data rows ──────────────────────────────────────────────────────
  it('renders rows with SKU, name, and quantity', async () => {
    const alerts = [
      buildSampleAlert({ product_id: 'p1', sku: 'SKU-001', name: 'Widget', current_qty: 5 }),
      buildSampleAlert({ product_id: 'p2', sku: 'SKU-002', name: 'Gadget', current_qty: 3 }),
    ];
    mockGetLowStockAlerts.mockResolvedValue(alerts);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('SKU-001')).toBeTruthy();
      expect(screen.getByText('Widget')).toBeTruthy();
      expect(screen.getByText('5')).toBeTruthy();
      expect(screen.getByText('SKU-002')).toBeTruthy();
      expect(screen.getByText('Gadget')).toBeTruthy();
      expect(screen.getByText('3')).toBeTruthy();
    });
  });

  it('applies "critical" CSS class when quantity is 0', async () => {
    const alerts = [buildSampleAlert({ product_id: 'p1', current_qty: 0 })];
    mockGetLowStockAlerts.mockResolvedValue(alerts);
    renderScreen();
    await waitFor(() => {
      const row = document.querySelector('.inventory-report-row');
      expect(row).toBeTruthy();
      expect(row!.className).toContain('critical');
      const qtySpan = document.querySelector('.inventory-report-qty');
      expect(qtySpan!.className).toContain('critical');
    });
  });

  it('applies "low" CSS class when quantity > 0 but <= threshold', async () => {
    const alerts = [buildSampleAlert({ product_id: 'p1', current_qty: 3, threshold: 10 })];
    mockGetLowStockAlerts.mockResolvedValue(alerts);
    renderScreen();
    await waitFor(() => {
      const row = document.querySelector('.inventory-report-row');
      expect(row!.className).toContain('low');
      const qtySpan = document.querySelector('.inventory-report-qty');
      expect(qtySpan!.className).toContain('low');
    });
  });

  it('applies no special class when quantity > threshold', async () => {
    const alerts = [buildSampleAlert({ product_id: 'p1', current_qty: 15, threshold: 10 })];
    mockGetLowStockAlerts.mockResolvedValue(alerts);
    renderScreen();
    await waitFor(() => {
      const row = document.querySelector('.inventory-report-row');
      expect(row!.className).not.toContain('critical');
      expect(row!.className).not.toContain('low');
    });
  });

  // ── Threshold ──────────────────────────────────────────────────────
  it('renders threshold input with default value 10', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      const input = screen.getByLabelText('Low stock threshold') as HTMLInputElement;
      expect(input.value).toBe('10');
    });
  });

  it('refetches when threshold changes', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      expect(mockGetLowStockAlerts).toHaveBeenCalledWith(10, HARNESS_SESSION_TOKEN);
    });
    mockGetLowStockAlerts.mockClear();

    const input = screen.getByLabelText('Low stock threshold') as HTMLInputElement;
    fireEvent.change(input, { target: { value: '5' } });

    await waitFor(() => {
      expect(mockGetLowStockAlerts).toHaveBeenCalledWith(5, HARNESS_SESSION_TOKEN);
    });
  });

  // A re-read must NOT replace the whole screen with the loading skeleton: the
  // threshold input the operator is typing into would unmount, losing focus
  // after the first keystroke and making the "10" → "1" → "10" path impossible.
  it('keeps the threshold control mounted while a re-read is in flight', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByLabelText('Low stock threshold')).toBeTruthy();
    });

    // Next read never settles: the screen is now in an in-flight re-read.
    mockGetLowStockAlerts.mockImplementation(() => new Promise(() => {}));
    fireEvent.change(screen.getByLabelText('Low stock threshold'), {
      target: { value: '5' },
    });

    await waitFor(() => {
      expect(mockGetLowStockAlerts).toHaveBeenCalledWith(5, HARNESS_SESSION_TOKEN);
    });
    expect(screen.getByLabelText('Low stock threshold')).toBeTruthy();
    expect(document.querySelector('.inventory-report-loading-skeleton')).toBeNull();
  });

  // A slow read for an OLDER threshold settling after a newer one must not
  // repaint the rows — it describes a filter the operator has moved past.
  it('ignores a slow response for an earlier threshold after a newer one landed', async () => {
    let resolveFirst: ((v: unknown[]) => void) | undefined;
    let resolveSecond: ((v: unknown[]) => void) | undefined;
    mockGetLowStockAlerts.mockReset();
    mockGetLowStockAlerts.mockImplementation((threshold: number) => {
      if (threshold === 10) {
        return new Promise((res) => { resolveFirst = res; });
      }
      return new Promise((res) => { resolveSecond = res; });
    });

    renderScreen();
    await waitFor(() => {
      expect(mockGetLowStockAlerts).toHaveBeenCalledWith(10, HARNESS_SESSION_TOKEN);
    });
    // The FIRST read must settle to reveal the threshold input at all: the
    // screen currently replaces its own controls with the skeleton while loading.
    resolveFirst?.([buildSampleAlert({ product_id: 'p-old', sku: 'OLD-1', name: 'Stale Row' })]);
    const input = await waitFor(() =>
      screen.getByLabelText('Low stock threshold') as HTMLInputElement,
    );

    // Second read starts for the new threshold.
    fireEvent.change(input, { target: { value: '5' } });
    await waitFor(() => {
      expect(mockGetLowStockAlerts).toHaveBeenCalledWith(5, HARNESS_SESSION_TOKEN);
    });
    resolveSecond?.([buildSampleAlert({ product_id: 'p-new', sku: 'NEW-1', name: 'Fresh Row' })]);
    await waitFor(() => {
      expect(screen.getByText('Fresh Row')).toBeTruthy();
    });

    // Simulate an in-flight first request whose response lands LATE: trigger a
    // third read (back to 10) and settle the OLD 10-response after the 5-response.
    let resolveThird: ((v: unknown[]) => void) | undefined;
    mockGetLowStockAlerts.mockImplementation((threshold: number) => {
      if (threshold === 10) return new Promise((res) => { resolveThird = res; });
      return new Promise((res) => { resolveSecond = res; });
    });
    fireEvent.change(screen.getByLabelText('Low stock threshold'), { target: { value: '10' } });
    await waitFor(() => {
      expect(mockGetLowStockAlerts).toHaveBeenCalledWith(10, HARNESS_SESSION_TOKEN);
    });
    // A stale response for the 5-threshold (the one the operator already left)
    // must not replace the pending 10 read's rows once it settles.
    resolveSecond?.([buildSampleAlert({ product_id: 'p-5', sku: 'OLD-5', name: 'Old Five Row' })]);
    resolveThird?.([buildSampleAlert({ product_id: 'p-10', sku: 'NEW-10', name: 'Fresh Ten Row' })]);
    await waitFor(() => {
      expect(screen.getByText('Fresh Ten Row')).toBeTruthy();
    });
    expect(screen.queryByText('Old Five Row')).toBeNull();
  });

  // ── Print & CSV ────────────────────────────────────────────────────
  it('renders Print button and calls printSalesReceipt on click', async () => {
    mockGetLowStockAlerts.mockResolvedValue([buildSampleAlert()]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Print')).toBeTruthy();
    });
    fireEvent.click(screen.getByText('Print'));
    await waitFor(() => {
      expect(mockPrintSalesReceipt).toHaveBeenCalledTimes(1);
    });
  });

  it('renders Export CSV button and triggers CSV download on click', async () => {
    mockGetLowStockAlerts.mockResolvedValue([buildSampleAlert()]);
    // jsdom may or may not provide these — always stub them
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    URL.createObjectURL = vi.fn(() => 'blob:test');
    URL.revokeObjectURL = vi.fn();
    const clickSpy = vi.fn();
    const origCreateElement = document.createElement.bind(document);
    const createElementSpy = vi.spyOn(document, 'createElement').mockImplementation((tag: string) => {
      const el = origCreateElement(tag);
      if (tag === 'a') {
        el.click = clickSpy;
      }
      return el;
    });

    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Export CSV')).toBeTruthy();
    });
    fireEvent.click(screen.getByText('Export CSV'));

    await waitFor(() => {
      expect(URL.createObjectURL).toHaveBeenCalled();
      expect(clickSpy).toHaveBeenCalled();
      expect(URL.revokeObjectURL).toHaveBeenCalled();
    });

    createElementSpy.mockRestore();
    URL.createObjectURL = origCreateObjectURL;
    URL.revokeObjectURL = origRevokeObjectURL;
  });

  // The file a merchant hands an accountant is dated when they open it, so it has
  // to name the STORE's day. Both stamps below read the UTC day:
  //   new Date().toISOString().slice(0, 10)
  // which for a +07:00 store ends at 07:00 local -- an instruction in the morning
  // exports yesterday's date onto today's stock list. The dashboard and EOD
  // exports next to it already anchor to the store (REP-03); this screen was the
  // last one still on UTC.
  it('stamps the CSV filename with the STORE day, not the UTC day', async () => {
    const zone = discriminatingStoreZone();
    assertCaseDiscriminates(zone);
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: zone.offset });
    mockGetLowStockAlerts.mockResolvedValue([buildSampleAlert()]);
    const createUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:fake');
    const revokeUrl = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    let downloadName = '';
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
      downloadName = this.download;
    });
    renderScreen();
    await waitFor(() => expect(screen.getByText('Export CSV')).toBeTruthy());
    // Retried until the store profile lands: the first clicks may still read the
    // UTC fallback while get_primary_location_scoped is in flight, and a single
    // click at that moment would make this pass or fail on scheduling.
    await waitFor(() => {
      fireEvent.click(screen.getByText('Export CSV'));
      expect(downloadName).toBe(`inventory-report-${expectedStoreDay(zone, 0)}.csv`);
    });
    // Without this the assertion above could hold on a rejected profile read that
    // happened to coincide with the store's day.
    expect(mockGetPrimaryLocationScoped).toHaveBeenCalled();
    clickSpy.mockRestore();
    createUrl.mockRestore();
    revokeUrl.mockRestore();
  });

  it('prints the STORE day on the report, not the UTC day', async () => {
    const zone = discriminatingStoreZone();
    assertCaseDiscriminates(zone);
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: zone.offset });
    mockGetLowStockAlerts.mockResolvedValue([buildSampleAlert()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Print')).toBeTruthy());
    await waitFor(() => {
      fireEvent.click(screen.getByText('Print'));
      const payload = mockPrintSalesReceipt.mock.calls.at(-1)?.[1] as Record<string, unknown> | undefined;
      expect(payload?.['date']).toBe(expectedStoreDay(zone, 0));
    });
    expect(mockGetPrimaryLocationScoped).toHaveBeenCalled();
  });

  it('exports cost, margin, and stock-value columns in the CSV', async () => {
    mockGetLowStockAlerts.mockResolvedValue([
      buildSampleAlert({ sku: 'SKU001', name: 'Widget', current_qty: 5, price_minor: 1500, cost_minor: 900 }),
    ]);
    const createUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:fake');
    const revokeUrl = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    renderScreen();
    await waitFor(() => expect(screen.getByText('Export CSV')).toBeTruthy());
    fireEvent.click(screen.getByText('Export CSV'));
    await waitFor(() => expect(clickSpy).toHaveBeenCalled());
    const blob = createUrl.mock.calls[0]![0] as Blob;
    const text = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsText(blob);
    });
    // Header line is unquoted; data cells containing special chars are quoted per RFC 4180.
    expect(text).toContain('Threshold,Unit Price,Unit Cost,Unit Margin,Margin,Stock Value');
    // Price $15.00, cost $9.00, unit margin $6.00, margin 40.0%, stock value $45.00
    // (id-ID locale renders decimals with commas: "$ 15,00").
    // Fields with commas (currency values) are quoted; Margin (40.0%) has no special chars, so unquoted.
    expect(text).toContain('"$ 15,00"');
    expect(text).toContain('"$ 9,00"');
    expect(text).toContain('"$ 6,00"');
    expect(text).toContain('40.0%'); // unquoted - no comma/quote/newline
    expect(text).toContain('"$ 45,00"');
    createUrl.mockRestore();
    revokeUrl.mockRestore();
    clickSpy.mockRestore();
  });

  // ── ARIA ───────────────────────────────────────────────────────────
  it('has role="region" with aria-label on the container', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      const region = screen.getByRole('region', { name: 'Inventory Report' });
      expect(region).toBeTruthy();
    });
  });

  it('renders the threshold label', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Threshold')).toBeTruthy();
    });
  });

  // ── The printed sheet's money is the currency of the rows it prints ─────
  //
  // `printReport` built the receipt wrapper's money as `{ minorUnits: 0, currency: 'USD' }`,
  // so an IDR store's printed stock sheet carried a USD footer (the HAL receipt prints
  // SUBTOTAL:/TOTAL: from exactly those values, receipt.rs:773-783). The amounts are
  // placeholders — this document is not a sale — but a placeholder that names a foreign
  // currency is still a claim about the money on the paper.
  it("prints the report's own currency on the sheet footer, not a hardcoded dollar", async () => {
    mockGetLowStockAlerts.mockResolvedValue([buildSampleAlert({ sku: 'SKU-IDR', name: 'Widget IDR', currency: 'IDR' })]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Print')).toBeTruthy();
    });
    fireEvent.click(screen.getByText('Print'));
    await waitFor(() => {
      expect(mockPrintSalesReceipt).toHaveBeenCalledTimes(1);
    });
    const args = mockPrintSalesReceipt.mock.calls[0]?.[1] as {
      items: Array<{ unitPrice: { currency: string } }>;
      subtotal: { currency: string };
      total: { currency: string };
    };
    expect(args.items[0]?.unitPrice.currency).toBe('IDR');
    expect(args.subtotal.currency).toBe('IDR');
    expect(args.total.currency).toBe('IDR');
  });

  // ── §B lock, stale settlements and the print failure tail (round 140) ──
  it('locks the whole report while the subscription is not active', () => {
    vi.mocked(useAdminGate).mockReturnValue({ locked: true, state: 'expired' });
    try {
      renderScreen();
      expect(screen.getByText('Administrative features locked')).toBeTruthy();
      // A locked report must not spend an IPC call on stock levels it cannot show.
      expect(mockGetLowStockAlerts).not.toHaveBeenCalled();
    } finally {
      vi.mocked(useAdminGate).mockReturnValue({ locked: false, state: 'active' });
    }
  });

  // The pre-existing stale case could never reach these guards: its second
  // resolver had already settled, so both answers landed in order. Here every
  // read stays pending until the case settles it, which is what makes a stale
  // success, a stale failure and a stale settle observable.
  it('drops a stale success and a stale failure, then lets the current read win', async () => {
    const reads: Array<{ resolve: (v: unknown[]) => void; reject: (e: unknown) => void }> = [];
    mockGetLowStockAlerts.mockReset();
    mockGetLowStockAlerts.mockImplementation(() => new Promise((resolve, reject) => {
      reads.push({ resolve, reject });
    }));

    renderScreen();
    await waitFor(() => expect(reads).toHaveLength(1));
    await act(async () => {
      reads[0]!.resolve([buildSampleAlert({ sku: 'A-1', name: 'First Row' })]);
    });
    await waitFor(() => expect(screen.getByText('First Row')).toBeTruthy());

    // Threshold 5 starts read 2; threshold 10 starts read 3 and strands read 2.
    fireEvent.change(screen.getByLabelText('Low stock threshold'), { target: { value: '5' } });
    await waitFor(() => expect(reads).toHaveLength(2));
    fireEvent.change(screen.getByLabelText('Low stock threshold'), { target: { value: '10' } });
    await waitFor(() => expect(reads).toHaveLength(3));

    // A stale SUCCESS must not paint over the read still in flight.
    await act(async () => {
      reads[1]!.resolve([buildSampleAlert({ sku: 'B-1', name: 'Stale Row' })]);
    });
    expect(screen.queryByText('Stale Row')).toBeNull();
    expect(screen.getByText('First Row')).toBeTruthy();

    // Threshold 20 strands read 3; a stale FAILURE must stay quiet.
    fireEvent.change(screen.getByLabelText('Low stock threshold'), { target: { value: '20' } });
    await waitFor(() => expect(reads).toHaveLength(4));
    await act(async () => {
      reads[2]!.reject(new Error('stale boom'));
    });
    expect(document.querySelector('.inventory-report-error')).toBeNull();
    expect(screen.queryByText('stale boom')).toBeNull();

    // The current read still owns the screen.
    await act(async () => {
      reads[3]!.resolve([buildSampleAlert({ sku: 'D-1', name: 'Final Row' })]);
    });
    expect(screen.getByText('Final Row')).toBeTruthy();
  });

  // The print call had no catch at all: the rejection escaped to the global
  // handler and reached the cashier as "Unexpected error".
  it('reports a failed print through the toast instead of escaping', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    mockGetLowStockAlerts.mockResolvedValue([buildSampleAlert()]);
    mockPrintSalesReceipt.mockRejectedValue(new Error('no receipt printer registered'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Print')).toBeTruthy());
    fireEvent.click(screen.getByText('Print'));
    await waitFor(() => {
      expect(errorSpy).toHaveBeenCalledWith('inventory report print failed', expect.any(Error));
    });
    await waitFor(() => {
      expect(document.querySelector('.toast__message')?.textContent)
        .toBe('Nothing was printed — check that a printer is set up and reachable');
    });
    // The raw plugin text must never reach the operator (ERR-05).
    expect(document.body.textContent).not.toContain('no receipt printer registered');
    errorSpy.mockRestore();
  });

  // An empty report still prints; with no row and no currency context the sheet
  // falls back to the house currency rather than naming a foreign one.
  it('prints an empty report in IDR when no row and no currency context exist', async () => {
    mockGetLowStockAlerts.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('No results found')).toBeTruthy());
    fireEvent.click(screen.getByText('Print'));
    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalledTimes(1));
    const payload = mockPrintSalesReceipt.mock.calls[0]?.[1] as {
      items: unknown[];
      subtotal: { currency: string };
      total: { currency: string };
    };
    expect(payload.items).toEqual([]);
    expect(payload.subtotal.currency).toBe('IDR');
    expect(payload.total.currency).toBe('IDR');
  });

  it('falls back to the sheet currency for a row that carries none', async () => {
    mockGetLowStockAlerts.mockResolvedValue([{ ...buildSampleAlert(), currency: null }]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Print')).toBeTruthy());
    fireEvent.click(screen.getByText('Print'));
    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalledTimes(1));
    const payload = mockPrintSalesReceipt.mock.calls[0]?.[1] as {
      items: Array<{ unitPrice: { currency: string } }>;
      subtotal: { currency: string };
    };
    expect(payload.items[0]?.unitPrice.currency).toBe('IDR');
    expect(payload.subtotal.currency).toBe('IDR');
  });

  // A zero-priced row has no margin to compute: the column must read 0.0% rather
  // than NaN% or an Infinity.
  it('exports 0.0% for a row with no price', async () => {
    mockGetLowStockAlerts.mockResolvedValue([buildSampleAlert({ price_minor: 0, cost_minor: 900 })]);
    const createUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:fake');
    const revokeUrl = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    renderScreen();
    await waitFor(() => expect(screen.getByText('Export CSV')).toBeTruthy());
    fireEvent.click(screen.getByText('Export CSV'));
    await waitFor(() => expect(clickSpy).toHaveBeenCalled());
    const blob = createUrl.mock.calls[0]![0] as Blob;
    const text = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsText(blob);
    });
    expect(text).toContain('0.0%');
    expect(text).not.toContain('NaN');
    createUrl.mockRestore();
    revokeUrl.mockRestore();
    clickSpy.mockRestore();
  });
});

// Coverage ceiling, measured (round 140): 56/56 statements, 14/14 functions,
// 40/41 branches. The last branch is `const sessionToken = rawToken || ''` at
// InventoryReportScreen.tsx:38 — a falsy raw token needs a mount outside the
// authenticated shell, which the routed tree never produces (AppProviders
// supplies the provider; the screen's own comment records the same fact).
