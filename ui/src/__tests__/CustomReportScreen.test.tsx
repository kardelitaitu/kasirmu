import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react';
import CustomReportScreen from '@/features/reports/CustomReportScreen';
import {
  assertCaseDiscriminates,
  discriminatingStoreZone,
  expectedStoreDay,
} from '@/__tests__/test-utils/storeZoneCase';

// Mock the buildCustomReport API
vi.mock('@/api/reports', () => ({
  buildCustomReport: vi.fn().mockResolvedValue({
    columns: ['id', 'total_minor', 'status'],
    rows: [
      ['1', '500', 'completed'],
      ['2', '300', 'completed'],
    ],
  }),
}));

// R36-06: the screen now fetches the primary store to anchor its default
// window. Unmocked, that call hits real invoke, rejects, and is swallowed --
// leaving the store-zone path untested while the suite stays green.
const mockGetPrimaryLocationScoped = vi.fn();
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

// The §B administrative gate and the CSV writer, both mutable so a case can
// pin the locked path and inspect the exported payload.
const { adminGate, csvApi } = vi.hoisted(() => ({
  adminGate: { locked: false },
  csvApi: { buildCsv: vi.fn(), downloadCsv: vi.fn() },
}));
vi.mock('@/contexts/SubscriptionContext', () => ({
  useAdminGate: () => ({ locked: adminGate.locked, state: 'active' }),
}));
vi.mock('@/features/reports/csv', () => ({
  buildCsv: (...args: unknown[]) => csvApi.buildCsv(...args),
  downloadCsv: (...args: unknown[]) => csvApi.downloadCsv(...args),
}));

// Mock Fluent
vi.mock('@fluent/react', () => ({
  Localized: ({ children, id }: { children: React.ReactNode; id: string }) => {
    if (React.isValidElement(children)) {
      return <span data-testid={`localized-${id}`}>{(children.props as { children?: React.ReactNode }).children ?? children}</span>;
    }
    return <span data-testid={`localized-${id}`}>{children}</span>;
  },
  useLocalization: () => ({
    l10n: {
      getString: (id: string, vars?: Record<string, string>) => {
        const strings: Record<string, string> = {
          'custom-report-title': 'Custom Report',
          'custom-report-dataset': 'Dataset',
          'custom-report-start': 'Start',
          'custom-report-end': 'End',
          'custom-report-columns': 'Columns',
          'custom-report-run': 'Run Report',
          'custom-report-results': 'Results',
          'custom-report-export-csv': 'Export CSV',
          'shared-loading': 'Loading…',
          'error-occurred': 'An error occurred',
          'no-results': 'No results found',
          'custom-report-no-columns-match': 'No columns match your search',
          // The screen resolves a failed run through l10nErrorMessage, so the
          // fallback key must be here or getString returns the raw id.
          'custom-report-error-run': 'The report could not be run. Please try again.',
          // Keys the component renders that this hand-maintained map never carried.
          // No case here asserts them, so getString returned the raw id silently.
          // Values copied verbatim from shared-ui/locales (curly holes rewritten to the
          // stub's brace form).
          'custom-report-page-of': 'Page {page}',
          'custom-report-truncated': 'Results limited to {limit} rows. Use pagination to view more.',
          'admin-locked-title': 'Administrative features locked',
          'admin-locked-message': 'Administrative SaaS features lock while the subscription is expired, paused, or unavailable. Selling continues under the offline grace policy. Verify your subscription online to restore access.',
          // a11y labels
          'custom-report-dataset-aria': 'Dataset',
          'custom-report-start-aria': 'Start date',
          'custom-report-end-aria': 'End date',
          'custom-report-search-placeholder': 'Search columns…',
          'custom-report-search-aria': 'Search columns',
          'custom-report-search-clear-aria': 'Clear search',
          'custom-report-columns-aria': 'Column selection',
          'custom-report-run-aria': 'Run report',
          'custom-report-region-aria': 'Custom Report Builder',
          'custom-report-export-aria': 'Export CSV',
          'custom-report-columns-selected': '{ $selected } / { $total } selected',
          // Pagination labels from shared-ui/locales/reports.ftl. Hole-free, so the
          // FTL text is also this stub's brace form verbatim.
          'custom-report-next-page': 'Next',
          'custom-report-prev-page': 'Previous',
        };
        let result = strings[id];
        if (result && vars) {
          result = result.replace(/\{\s*\$(\w+)\s*\}/g, (_, key) => vars[key] ?? `{$${key}}`);
        }
        return result ?? id;
      },
    },
  }),
}));

// Mock Card and Button components
vi.mock('@/components/Card', () => ({
  Card: ({ children, className }: { children: React.ReactNode; className?: string }) => (
    <div data-testid="card" className={className}>{children}</div>
  ),
}));

vi.mock('@/components/Button', () => ({
  Button: ({ children, onClick, disabled, variant }: {
    children: React.ReactNode;
    onClick?: () => void;
    disabled?: boolean;
    variant?: string;
  }) => (
    <button onClick={onClick} disabled={disabled} data-variant={variant}>{children}</button>
  ),
}));

/** Helper: get the column listbox element and query within it. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function getColumnItems() {
  const listbox = screen.getByRole('listbox');
  return within(listbox).getAllByRole('option');
}

/** Helper: get all checkboxes within the column listbox. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function getColumnCheckboxes() {
  const listbox = screen.getByRole('listbox');
  return within(listbox).getAllByRole('checkbox') as HTMLInputElement[];
}

describe('CustomReportScreen', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // Store profile with no timezone -> the UTC fallback, so pre-existing
    // assertions stay meaningful. Must come after clearAllMocks().
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
  });

  
  it('anchors the default window to the primary store timezone (R36-06)', async () => {
    const zone = discriminatingStoreZone();
    assertCaseDiscriminates(zone);
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: zone.offset });
    render(<CustomReportScreen />);

    await waitFor(() => {
      expect((screen.getByLabelText('End date') as HTMLInputElement).value).toBe(expectedStoreDay(zone, 0));
      expect((screen.getByLabelText('Start date') as HTMLInputElement).value).toBe(expectedStoreDay(zone, 30));
    });
    expect(mockGetPrimaryLocationScoped).toHaveBeenCalled();
  });

  it('does not clobber a window the operator already edited (R36-06)', async () => {
    const zone = discriminatingStoreZone();
    // Hold the store response open so the edit provably precedes it.
    let resolveStore: (v: unknown) => void = () => undefined;
    mockGetPrimaryLocationScoped.mockReturnValue(new Promise((r) => { resolveStore = r; }));
    render(<CustomReportScreen />);

    const startInput = screen.getByLabelText('Start date') as HTMLInputElement;
    fireEvent.change(startInput, { target: { value: '2026-01-05' } });

    resolveStore({ id: 'store-a', name: 'Store A', timezone: zone.offset });
    await waitFor(() => {
      const input = screen.getByLabelText('Start date') as HTMLInputElement;
      expect(input.value).toBe('2026-01-05');
    });
  });

  it('renders the title and config card', () => {
    render(<CustomReportScreen />);
    expect(screen.getByText('Custom Report')).toBeTruthy();
    expect(screen.getByLabelText('Dataset')).toBeTruthy();
    expect(screen.getByText('Run Report')).toBeTruthy();
  });

  it('renders all 6 datasets in the selector', () => {
    render(<CustomReportScreen />);
    const select = screen.getByLabelText('Dataset') as HTMLSelectElement;
    expect(select.options.length).toBe(6);
    const opts = select.options;
    expect(opts[0]!.text).toBe('Sales History');
    expect(opts[1]!.text).toBe('Current Inventory');
    expect(opts[2]!.text).toBe('Customers');
    expect(opts[3]!.text).toBe('Staff');
    expect(opts[4]!.text).toBe('Tax Rates');
    expect(opts[5]!.text).toBe('Shifts');
  });

  it('shows date pickers for date-filtered datasets (sales)', () => {
    render(<CustomReportScreen />);
    expect(screen.getByLabelText('Start date')).toBeTruthy();
    expect(screen.getByLabelText('End date')).toBeTruthy();
  });

  it('hides date pickers for non-date-filtered datasets', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Dataset'), { target: { value: 'inventory' } });
    expect(screen.queryByLabelText('Start date')).toBeNull();
    expect(screen.queryByLabelText('End date')).toBeNull();
  });

  it('renders all columns in the drag-and-drop list for sales dataset', () => {
    render(<CustomReportScreen />);
    const items = getColumnItems();
    expect(items.length).toBe(6);
    expect(screen.getByText('Sale ID')).toBeTruthy();
    expect(screen.getByText('Status')).toBeTruthy();
  });

  it('toggles column selection on checkbox click', async () => {
    render(<CustomReportScreen />);
    const checkboxes = getColumnCheckboxes();
    expect(checkboxes[0]!.checked).toBe(true);

    fireEvent.click(checkboxes[0]!);
    await waitFor(() => {
      const updated = getColumnCheckboxes();
      expect(updated[0]!.checked).toBe(false);
    });

    fireEvent.click(getColumnCheckboxes()[0]!);
    await waitFor(() => {
      const updated = getColumnCheckboxes();
      expect(updated[0]!.checked).toBe(true);
    });
  });

  it('shows selected count', () => {
    render(<CustomReportScreen />);
    expect(screen.getByText('6 / 6 selected')).toBeTruthy();
  });

  it('updates selected count when toggling a column', async () => {
    render(<CustomReportScreen />);
    const checkboxes = getColumnCheckboxes();

    fireEvent.click(checkboxes[0]!);
    await waitFor(() => {
      expect(screen.getByText(/5 \/ 6 selected/)).toBeTruthy();
    });

    fireEvent.click(checkboxes[1]!);
    await waitFor(() => {
      expect(screen.getByText(/4 \/ 6 selected/)).toBeTruthy();
    });
  });

  it('filters columns by search term', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Search columns'), { target: { value: 'total' } });
    const items = getColumnItems();
    expect(items.length).toBe(1);
    expect(screen.getByText('Total')).toBeTruthy();
  });

  it('shows no-match message when search yields no results', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Search columns'), { target: { value: 'zzzznotexist' } });
    expect(screen.getByText('No columns match your search')).toBeTruthy();
  });

  it('clears search when clicking clear button', () => {
    render(<CustomReportScreen />);
    const searchInput = screen.getByLabelText('Search columns') as HTMLInputElement;
    fireEvent.change(searchInput, { target: { value: 'total' } });
    expect(searchInput.value).toBe('total');

    fireEvent.click(screen.getByLabelText('Clear search'));
    expect(searchInput.value).toBe('');
  });

  it('switches columns when dataset changes', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Dataset'), { target: { value: 'inventory' } });
    const items = getColumnItems();
    expect(items.length).toBe(6);
    expect(screen.getByText('SKU')).toBeTruthy();
    expect(screen.getByText('Barcode')).toBeTruthy();
  });

  it('switches to customers dataset', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Dataset'), { target: { value: 'customers' } });
    const items = getColumnItems();
    expect(items.length).toBe(7);
    expect(screen.getByText('Customer ID')).toBeTruthy();
    expect(screen.getByText('Loyalty Points')).toBeTruthy();
  });

  it('switches to staff dataset', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Dataset'), { target: { value: 'staff' } });
    const items = getColumnItems();
    expect(items.length).toBe(5);
    expect(screen.getByText('Username')).toBeTruthy();
    expect(screen.getByText('Display Name')).toBeTruthy();
  });

  it('shows date pickers for customers', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Dataset'), { target: { value: 'customers' } });
    expect(screen.getByLabelText('Start date')).toBeTruthy();
    expect(screen.getByLabelText('End date')).toBeTruthy();
  });

  it('hides date pickers for staff', () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('Dataset'), { target: { value: 'staff' } });
    expect(screen.queryByLabelText('Start date')).toBeNull();
  });

  it('runs report and shows results', async () => {
    render(<CustomReportScreen />);
    fireEvent.click(screen.getByText('Run Report'));

    await waitFor(() => {
      expect(screen.getByText('Results')).toBeTruthy();
    });
    // Sale ID appears in both column list and table header — use getAllByText
    const saleIdElements = screen.getAllByText('Sale ID');
    expect(saleIdElements.length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText('Total').length).toBeGreaterThanOrEqual(1);
  });

  it('disables Run Report button when no columns selected', async () => {
    render(<CustomReportScreen />);
    const checkboxes = getColumnCheckboxes();
    for (const cb of checkboxes) {
      fireEvent.click(cb);
    }
    await waitFor(() => {
      const runBtn = screen.getByRole('button', { name: /run report/i });
      expect(runBtn).toBeDisabled();
    });
  });

  it('shows error message when API call fails', async () => {
    const { buildCustomReport } = await import('@/api/reports');
    vi.mocked(buildCustomReport).mockRejectedValueOnce(new Error('Server is down'));

    render(<CustomReportScreen />);
    fireEvent.click(screen.getByText('Run Report'));

    // The banner must never print the rejection. Typed AppErrors resolve to the
    // shared app-error-* copy; an untyped Error (what this throws) falls back to
    // the screen's own key. Asserting the safe copy AND the absence of the raw
    // text is the only pair that can fail when the leak returns.
    await waitFor(() => {
      expect(screen.getByText(/The report could not be run/)).toBeTruthy();
    });
    expect(screen.queryByText(/Server is down/)).toBeNull();
  });
});

describe('CustomReportScreen — the page cursor belongs to one query', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
  });

  /**
   * The pager only renders for a TRUNCATED response (`result.truncated`), which is
   * the only way an operator reaches page 2 at all — so every case here answers
   * truncated and the pager is genuinely on screen.
   */
  async function mockTruncatedReport() {
    const { buildCustomReport } = await import('@/api/reports');
    vi.mocked(buildCustomReport).mockResolvedValue({
      columns: ['id', 'total_minor'],
      rows: [['1', '500']],
      truncated: true,
    });
    return vi.mocked(buildCustomReport);
  }

  function requestedOffsets(buildCustomReport: { mock: { calls: unknown[][] } }): (number | undefined)[] {
    return buildCustomReport.mock.calls.map(
      ([req]) => (req as { offset?: number }).offset,
    );
  }

  it('advances the offset when the pager moves', async () => {
    const buildCustomReport = await mockTruncatedReport();
    render(<CustomReportScreen />);
    fireEvent.click(screen.getByText('Run Report'));
    await waitFor(() => {
      expect(requestedOffsets(buildCustomReport)).toEqual([0]);
    });

    fireEvent.click(screen.getByText('Next'));
    await waitFor(() => {
      expect(requestedOffsets(buildCustomReport)).toEqual([0, 1000]);
    });
  });

  it('returns to the first page when the dataset changes', async () => {
    // CUSTOM-REPORT-PAGE-SURVIVES-QUERY-01. `page` fed runReport's offset and the
    // paged re-run effect, but no query change ever reset it: paging to 2, then
    // switching dataset, asked the NEW dataset for offset 1000 — a table with no
    // rows on top of a dataset that has them. The pager is hidden whenever a
    // response is not truncated, so Prev was not even reachable: the screen was
    // stuck on an empty page for that dataset until a reload.
    const buildCustomReport = await mockTruncatedReport();
    render(<CustomReportScreen />);
    fireEvent.click(screen.getByText('Run Report'));
    await waitFor(() => {
      expect(requestedOffsets(buildCustomReport)).toEqual([0]);
    });

    fireEvent.click(screen.getByText('Next'));
    await waitFor(() => {
      expect(requestedOffsets(buildCustomReport)).toEqual([0, 1000]);
    });

    fireEvent.change(screen.getByLabelText('Dataset'), { target: { value: 'staff' } });
    fireEvent.click(screen.getByText('Run Report'));

    await waitFor(() => {
      const offsets = requestedOffsets(buildCustomReport);
      expect(offsets[offsets.length - 1]).toBe(0);
    });
  });

  it('returns to the first page when the date range changes', async () => {
    const buildCustomReport = await mockTruncatedReport();
    render(<CustomReportScreen />);
    fireEvent.click(screen.getByText('Run Report'));
    await waitFor(() => {
      expect(requestedOffsets(buildCustomReport)).toEqual([0]);
    });

    fireEvent.click(screen.getByText('Next'));
    await waitFor(() => {
      expect(requestedOffsets(buildCustomReport)).toEqual([0, 1000]);
    });

    fireEvent.change(screen.getByLabelText('Start date'), { target: { value: '2026-01-05' } });
    fireEvent.click(screen.getByText('Run Report'));

    await waitFor(() => {
      const offsets = requestedOffsets(buildCustomReport);
      expect(offsets[offsets.length - 1]).toBe(0);
    });
  });
});

// ── Coverage ceiling, measured (2026-12-26) ──────────────────────
// CustomReportScreen.tsx is at 143/145 statements, 37/37 functions and 67/75
// branches over this file. The two statements left cannot be reached from the
// UI:
//   :142  the "remaining keys not yet in the order" loop — columnOrder is
//         seeded from the same dataset definition and rebuilt whenever the
//         dataset changes, so it always already contains every key.
//   :264  exportCsv's early return — the Export button only renders inside
//         the hasResults branch, which requires result.rows.length > 0.
// ─────────────────────────────────────────────────────────────────
// ── Builder seams: the gate, the drag reorder, the export and the pager ──
// The suites above read the configuration surface; these drive the three
// write paths it feeds (column order, CSV payload, page cursor) and the §B
// lock that sits in front of all of them.
describe('CustomReportScreen — builder seams (gate, drag order, export, pager)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    adminGate.locked = false;
    csvApi.buildCsv.mockReturnValue('CSV-BODY');
    mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'store-a', name: 'Store A', timezone: null });
  });
  afterEach(() => {
    adminGate.locked = false;
  });

  async function runAndWait() {
    const { buildCustomReport } = await import('@/api/reports');
    fireEvent.click(screen.getByText('Run Report'));
    await waitFor(() => {
      expect(screen.getByText('Results')).toBeTruthy();
    });
    return vi.mocked(buildCustomReport);
  }

  function lastRequest(api: { mock: { calls: unknown[][] } }): Record<string, unknown> {
    const [req] = api.mock.calls[api.mock.calls.length - 1] as [Record<string, unknown>];
    return req;
  }

  it('locks the whole builder behind the §B administrative gate', () => {
    adminGate.locked = true;
    render(<CustomReportScreen />);

    expect(screen.getByText('Administrative features locked')).toBeTruthy();
    // The builder never mounts: no dataset picker, no column list, no Run.
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(screen.queryByText('Run Report')).toBeNull();
  });

  it('moves a column to a later position and sends the new order to the report', async () => {
    render(<CustomReportScreen />);
    const items = getColumnItems();
    expect(items.map((el) => el.textContent)).toEqual([
      expect.stringContaining('Sale ID'),
      expect.stringContaining('Total'),
      expect.stringContaining('Currency'),
      expect.stringContaining('Created'),
      expect.stringContaining('Status'),
      expect.stringContaining('Customer'),
    ]);

    // Drag the first column onto the third slot.
    fireEvent.dragStart(items[0]!);
    fireEvent.dragOver(items[2]!, { dataTransfer: { dropEffect: 'none' } });
    expect(items[2]!.classList.contains('drag-over')).toBe(true);
    fireEvent.drop(items[2]!);
    fireEvent.dragEnd(items[2]!);

    // The highlight is gone and the list itself is reordered.
    expect(document.querySelector('.custom-report-col-item.drag-over')).toBeNull();
    const reordered = getColumnItems();
    expect(reordered.map((el) => el.textContent)).toEqual([
      expect.stringContaining('Total'),
      expect.stringContaining('Currency'),
      expect.stringContaining('Sale ID'),
      expect.stringContaining('Created'),
      expect.stringContaining('Status'),
      expect.stringContaining('Customer'),
    ]);

    // and the request carries that order, not the definition's.
    const api = await runAndWait();
    expect(lastRequest(api)['columns']).toEqual(['total_minor', 'currency', 'id', 'created_at', 'status', 'customer_id']);
  });

  it('ignores a drop with no drag in progress', async () => {
    render(<CustomReportScreen />);
    const items = getColumnItems();
    fireEvent.drop(items[2]!);

    expect(getColumnItems().map((el) => el.textContent)[0]).toContain('Sale ID');
    const api = await runAndWait();
    expect(lastRequest(api)['columns']).toEqual(['id', 'total_minor', 'currency', 'created_at', 'status', 'customer_id']);
  });

  it('ignores a drop on the row it was dragged from', async () => {
    render(<CustomReportScreen />);
    const items = getColumnItems();
    fireEvent.dragStart(items[1]!);
    fireEvent.dragOver(items[1]!, { dataTransfer: { dropEffect: 'none' } });
    fireEvent.drop(items[1]!);

    const api = await runAndWait();
    expect(lastRequest(api)['columns']).toEqual(['id', 'total_minor', 'currency', 'created_at', 'status', 'customer_id']);
  });

  it('clears the drag-over highlight when the drag ends without a drop', () => {
    render(<CustomReportScreen />);
    const items = getColumnItems();
    fireEvent.dragStart(items[0]!);
    fireEvent.dragOver(items[3]!, { dataTransfer: { dropEffect: 'none' } });
    expect(items[3]!.classList.contains('drag-over')).toBe(true);

    fireEvent.dragEnd(items[3]!);
    expect(document.querySelector('.custom-report-col-item.drag-over')).toBeNull();
  });

  it('exports the rendered rows with a dataset-and-range filename', async () => {
    // clearAllMocks() keeps implementations, so the previous describe's
    // truncated fixture would otherwise be the response this case exports.
    const { buildCustomReport } = await import('@/api/reports');
    vi.mocked(buildCustomReport).mockResolvedValue({
      columns: ['id', 'total_minor', 'status'],
      rows: [['1', '500', 'completed'], ['2', '300', 'completed']],
      truncated: false,
    });
    render(<CustomReportScreen />);
    await runAndWait();

    fireEvent.click(screen.getByText('Export CSV'));

    expect(csvApi.buildCsv).toHaveBeenCalledWith(
      ['id', 'total_minor', 'status'],
      [['1', '500', 'completed'], ['2', '300', 'completed']],
    );
    expect(csvApi.downloadCsv).toHaveBeenCalledTimes(1);
    const [csvBody, filename] = csvApi.downloadCsv.mock.calls[0] as [string, string];
    expect(csvBody).toBe('CSV-BODY');
    expect(filename).toMatch(/^custom-report-sales-\d{4}-\d{2}-\d{2}-\d{4}-\d{2}-\d{2}\.csv$/);
  });

  it('runs the report against an edited end date', async () => {
    render(<CustomReportScreen />);
    fireEvent.change(screen.getByLabelText('End date'), { target: { value: '2026-02-11' } });

    const api = await runAndWait();
    expect(lastRequest(api)['end_date']).toBe('2026-02-11');
  });

  it('returns to the previous page from the pager', async () => {
    const { buildCustomReport } = await import('@/api/reports');
    vi.mocked(buildCustomReport).mockResolvedValue({
      columns: ['id', 'total_minor'],
      rows: [['1', '500']],
      truncated: true,
    });
    render(<CustomReportScreen />);
    fireEvent.click(screen.getByText('Run Report'));
    await waitFor(() => {
      expect(screen.getByText('Next')).toBeTruthy();
    });

    const previous = screen.getByText('Previous').closest('button') as HTMLButtonElement;
    expect(previous.disabled).toBe(true);

    fireEvent.click(screen.getByText('Next'));
    await waitFor(() => {
      const offsets = vi.mocked(buildCustomReport).mock.calls.map(([req]) => (req as { offset?: number }).offset);
      expect(offsets).toEqual([0, 1000]);
    });

    await waitFor(() => {
      expect((screen.getByText('Previous').closest('button') as HTMLButtonElement).disabled).toBe(false);
    });
    fireEvent.click(screen.getByText('Previous'));
    await waitFor(() => {
      const offsets = vi.mocked(buildCustomReport).mock.calls.map(([req]) => (req as { offset?: number }).offset);
      expect(offsets).toEqual([0, 1000, 0]);
    });
  });
});
