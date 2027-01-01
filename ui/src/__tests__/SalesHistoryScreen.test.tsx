import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, act, fireEvent, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
// renderWithProviders* (not renderWithFluentSync): the reprint button now reports a
// failed print through the toast context, so the screen needs a ToastProvider.
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import { formatStoreTimestamp } from '@/features/sales/eodReportRows';
import salesFtl from '@/locales/sales.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/api/sales', () => ({
  // Added so the scoped/ambient choice is assertable. The block originally listed the ambient
  // pair alongside voidSaleScoped and listRefundsScoped, which encoded the same asymmetry the
  // screen had: writes scoped, reads not.
  listSalesScoped: vi.fn(),
  getSaleScoped: vi.fn(),
  printSalesReceipt: vi.fn(),
  listRefundsScoped: vi.fn(),
  voidSaleScoped: vi.fn(),
  stampFakturPajakScoped: vi.fn(),
  createFakturPenggantiScoped: vi.fn(),
  // Both were ABSENT, so `handleIssueTaxInvoice` threw on its first call and no case
  // exercised it. The statutory-invoice surface of this screen was untested until
  // round 149, longer than any other write on it.
  issueTaxInvoiceScoped: vi.fn(),
  getSaleStatutoryNumberScoped: vi.fn(),
}));

vi.mock('@/api/staff', () => ({
  listStaffScoped: vi.fn(),
}));

vi.mock('@/api/reports', () => ({
  getSaleLineMarginsScoped: vi.fn(),
}));

// Mirrors AuthContext.hasPermission: the grant list decides when present
// (`*` and `domain:*` wildcards included), else the caller's role fallback.
// `mockPermissions.current` is a mutable list so a case can switch from the
// manager role to the STAFF preset without re-mocking the module.
const mockPermissions = vi.hoisted(() => ({ current: undefined as string[] | undefined }));
// Mutable so a case can model the STAFF preset, where the ROLE says cashier and the
// GRANTS say sales:process. Both halves matter: reverting a gate to `isManager` must
// fail these cases, which it cannot if the mock always reports a manager.
const mockIsManager = vi.hoisted(() => ({ current: true }));
vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', display_name: 'Cashier', role_name: mockIsManager.current ? 'manager' : 'cashier' },
    isManager: mockIsManager.current,
    hasPermission: (perm: string, fallback: boolean) => {
      const granted = mockPermissions.current;
      if (granted === undefined) return fallback;
      const domain = perm.includes(':') ? perm.split(':')[0]! : perm;
      return granted.some((k) => k === perm || k === '*' || k === `${domain}:*`);
    },
  }),
}));

// Mutable so a case can drop the token after the detail is open and watch the
// invoice actions' refusal arms run (round 172).
const wsToken = vi.hoisted(() => ({ current: 'session-1' as string | null }));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsToken.current }),
}));

vi.mock('@/features/sales/RefundModal', () => ({
  // onRefunded is wired to the screen's handleRefunded: the completion path
  // (invalidate the cached sale, re-read refunds, reload the list) is a
  // different callback from onClose and was unreachable through this stub.
  default: ({ onClose, onRefunded }: { onClose: () => void; onRefunded?: () => void }) => (
    <div role="dialog" aria-label="refund-modal">
      <button onClick={onClose}>Close Refund</button>
      <button onClick={onRefunded}>Complete Refund</button>
    </div>
  ),
}));

import SalesHistoryScreen from '@/features/sales/SalesHistoryScreen';
import {
  listSalesScoped,
  getSaleScoped,
  printSalesReceipt,
  listRefundsScoped,
  stampFakturPajakScoped,
  createFakturPenggantiScoped,
  issueTaxInvoiceScoped,
  getSaleStatutoryNumberScoped,
  voidSaleScoped,
  type SaleDetail,
} from '@/api/sales';
import { listStaffScoped } from '@/api/staff';
import { getSaleLineMarginsScoped } from '@/api/reports';
import { readFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));

const mockListSalesScoped = listSalesScoped as ReturnType<typeof vi.fn>;
const mockGetSaleScoped = getSaleScoped as ReturnType<typeof vi.fn>;
const mockPrintSalesReceipt = printSalesReceipt as ReturnType<typeof vi.fn>;
const mockListRefunds = listRefundsScoped as ReturnType<typeof vi.fn>;
const mockStampFakturPajakScoped = stampFakturPajakScoped as ReturnType<typeof vi.fn>;
const mockVoidSale = voidSaleScoped as ReturnType<typeof vi.fn>;
const mockCreateFakturPenggantiScoped = createFakturPenggantiScoped as ReturnType<typeof vi.fn>;
const mockIssueTaxInvoiceScoped = issueTaxInvoiceScoped as ReturnType<typeof vi.fn>;
const mockGetSaleStatutoryNumberScoped = getSaleStatutoryNumberScoped as ReturnType<typeof vi.fn>;
const mockListStaff = listStaffScoped as ReturnType<typeof vi.fn>;
const mockGetSaleLineMargins = getSaleLineMarginsScoped as ReturnType<typeof vi.fn>;



const sampleSales = [
  {
    id: 'sale-001-aaaa-bbbb-cccc-ddddeeee', status: 'completed',
    createdAt: '2026-07-07T10:00:00.000Z', total: { minor_units: 50000, currency: 'IDR' },
    lineCount: 2, paymentMethod: 'cash', userId: 'user-1',
  },
  {
    id: 'sale-002-aaaa-bbbb-cccc-ddddefff', status: 'pending',
    createdAt: '2026-07-07T11:00:00.000Z', total: { minor_units: 25000, currency: 'IDR' },
    lineCount: 1, paymentMethod: 'card', userId: 'user-2',
  },
  {
    id: 'sale-003-aaaa-bbbb-cccc-ddddaaaa', status: 'voided',
    createdAt: '2026-07-06T09:00:00.000Z', total: { minor_units: 10000, currency: 'IDR' },
    lineCount: 1, paymentMethod: null, userId: 'user-1',
  },
];

const sampleStaff = [
  { id: 'user-1', display_name: 'Alice' },
  { id: 'user-2', display_name: 'Bob' },
];

const sampleDetail: SaleDetail = {
  id: 'sale-001-aaaa-bbbb-cccc-ddddeeee', status: 'completed',
  createdAt: '2026-07-07T10:00:00.000Z', total: { minor_units: 50000, currency: 'IDR' },
  subtotal: { minor_units: 50000, currency: 'IDR' },
  taxTotal: { minor_units: 0, currency: 'IDR' },
  lineCount: 1,
  paymentMethod: 'cash', userId: 'user-1',
  tenderedMinor: 100000,
  displayCode: null, taxEstimateNote: null, fakturPajak: null,
  statutoryNumber: null, discountPercent: 0, discountLabel: null,
  tipMinor: 0, serviceChargeMinor: 0, refundedQtyByLine: {},
  lines: [
    { id: 'line-1', sale_id: 'sale-001-aaaa-bbbb-cccc-ddddeeee', sku: 'SKU-001', qty: 2,
      unit_price: { minor_units: 25000, currency: 'IDR' },
      line_total: { minor_units: 50000, currency: 'IDR' }, line_position: 1,
      tax_amount: { minor_units: 0, currency: 'IDR' }, tax_rate_id: null,
      tax_breakdown_json: null, serial_number: null, course: null,
      modifiers_json: null },
  ],
};

/** Minimal RFC 4180 reader: honours quoted fields and doubled quotes. */
function parseCsvRows(csv: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = '';
  let quoted = false;
  for (let i = 0; i < csv.length; i++) {
    const ch = csv[i]!;
    if (quoted) {
      if (ch === '"') {
        if (csv[i + 1] === '"') { cell += '"'; i++; } else { quoted = false; }
      } else {
        cell += ch;
      }
      continue;
    }
    if (ch === '"') { quoted = true; continue; }
    if (ch === ',') { row.push(cell); cell = ''; continue; }
    if (ch === '\n') { row.push(cell); rows.push(row); row = []; cell = ''; continue; }
    if (ch === '\r') continue;
    cell += ch;
  }
  row.push(cell);
  rows.push(row);
  return rows;
}

describe('SalesHistoryScreen', () => {
  beforeEach(() => {
    mockListStaff.mockResolvedValue(sampleStaff);
    mockGetSaleLineMargins.mockResolvedValue([]);
  });

  // ── Rendering ─────────────────────────────────────────────────

  it('renders the title', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: [], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Sales History')).toBeInTheDocument();
    });
  });

  it('shows loading skeleton', async () => {
    mockListSalesScoped.mockReturnValue(new Promise(() => {}));
    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    const skeleton = container.querySelector('.sales-history-loading-skeleton');
    expect(skeleton).toBeInTheDocument();
    expect(skeleton?.getAttribute('aria-hidden')).toBe('true');
  });

  it('shows empty state when no sales exist', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: [], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('No sales recorded yet')).toBeInTheDocument();
    });
  });

  // ── C1.2 history-cap teaser ──────────────────────────────────

  it('shows the 3-month history cap teaser with an upgrade CTA (C1.2)', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: true });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText(/more than 3 months of sales history/i)).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: /upgrade/i })).toBeInTheDocument();
  });

  it('hides the history cap teaser when the tier is unlimited (C1.2)', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Alice').length).toBeGreaterThanOrEqual(1);
    });
    expect(screen.queryByText(/more than 3 months of sales history/i)).not.toBeInTheDocument();
  });

  // ── Table rendering ──────────────────────────────────────────

  it('displays sales in the table with cashier names', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      // Cashier names appear in table cells AND the cashier filter dropdown.
      expect(screen.getAllByText('Alice').length).toBeGreaterThanOrEqual(1);
      expect(screen.getAllByText('Bob').length).toBeGreaterThanOrEqual(1);
    });
    // Status text appears in both filter chips and badges — use getAllByText.
    expect(screen.getAllByText('Completed').length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText('Voided').length).toBeGreaterThanOrEqual(1);
  });

  it('labels the actions column header with text inside the th, not an empty aria-label cell', async () => {
    // axe empty-table-header: an otherwise-empty <th aria-label="Actions">
    // contains no text a screen reader can see. The header cell now holds a
    // visually-hidden <span class="sr-only">Actions</span>.
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Alice').length).toBeGreaterThanOrEqual(1);
    });
    const actionsHeader = screen.getByRole('columnheader', { name: 'Actions' });
    expect(actionsHeader.querySelector('.sr-only')?.textContent).toBe('Actions');
    expect(actionsHeader).not.toHaveAttribute('aria-label');
  });

  it('shows status filter chips', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: [], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('All')).toBeInTheDocument();
    });
    // "Completed", "Pending", "Voided" appear only in filter chips (no table).
    expect(screen.getByText('Completed')).toBeInTheDocument();
    expect(screen.getByText('Pending')).toBeInTheDocument();
    expect(screen.getByText('Voided')).toBeInTheDocument();
  });

  it('filters sales by status when a filter chip is clicked', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      // First sale's truncated ID should appear in the table.
      expect(screen.getByText(/sale-001/)).toBeInTheDocument();
      expect(screen.getByText(/sale-002/)).toBeInTheDocument();
    });

    // Click the "Voided" filter chip.
    const voidedChip = screen.getByRole('radio', { name: /voided/i });
    await user.click(voidedChip);

    // After filtering, only the Voided sale (sale-003) remains.
    // The Completed (sale-001) and Pending (sale-002) sale IDs should be gone.
    await waitFor(() => {
      expect(screen.queryByText(/sale-001/)).not.toBeInTheDocument();
      expect(screen.queryByText(/sale-002/)).not.toBeInTheDocument();
    });
  });
  // ── Status label rendering (wire values are lowercase) ──────
  // The fixtures used to carry capitalised statuses ('Completed'), matching the screen's
  // switch while the real wire value is lowercase (SaleStatus::as_stored_str,
  // foundation/src/enums.rs:40). With both sides capitalised the mapper's default branch
  // was never exercised, so a sale that should read "Pending" rendered "Completed" and
  // the suite stayed green. These cases drive the real spellings and grade the TABLE cell,
  // not the filter chips -- getAllByText('Completed') matches a chip too, which is how the
  // original assertion could not fail.
  it('labels each row with the status the wire actually carries', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText(/sale-001/)).toBeInTheDocument();
    });
    // Rows are sorted by date, not by fixture order, so address each one by its id.
    const rowFor = (fragment: string): Element => {
      const row = Array.from(document.querySelectorAll('tbody tr'))
        .find((r) => (r.textContent ?? '').includes(fragment));
      expect(row, `a table row containing ${fragment}`).toBeDefined();
      return row!;
    };
    // The regression this guards: every unrecognised status collapsed to 'Completed', so a
    // pending and a voided sale both read "Completed" while the chips looked correct.
    expect(rowFor('sale-001').textContent).toContain('Completed');
    expect(rowFor('sale-002').textContent).toContain('Pending');
    expect(rowFor('sale-003').textContent).toContain('Voided');
    expect(rowFor('sale-002').textContent).not.toContain('Completed');
    expect(rowFor('sale-003').textContent).not.toContain('Completed');
  });

  it('gives an active sale its own label instead of the default', async () => {
    const activeSale = { ...sampleSales[0], id: 'sale-active-0000', status: 'active' };
    mockListSalesScoped.mockResolvedValue({ sales: [activeSale], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    // Exactly one sale is returned, so the single body row IS that sale.
    await waitFor(() => {
      expect(document.querySelectorAll('tbody tr').length).toBe(1);
    });
    const row = document.querySelectorAll('tbody tr')[0];
    expect(row?.textContent).toContain('In progress');
    expect(row?.textContent).not.toContain('Completed');
  });
  it('says the status is unknown instead of pretending the sale completed', async () => {
    // A status the UI has never seen (a newer backend, a half-migrated row) must not be
    // shown as the most reassuring of the four states. This is the same contract
    // TableManagementScreen already keeps with `tables-status-unknown`.
    const oddSale = { ...sampleSales[0], id: 'sale-odd-0000', status: 'refunded' };
    mockListSalesScoped.mockResolvedValue({ sales: [oddSale], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(document.querySelectorAll('tbody tr').length).toBe(1);
    });
    const row = document.querySelectorAll('tbody tr')[0];
    expect(row?.textContent).toContain('Unknown status');
    expect(row?.textContent).not.toContain('Completed');
  });

  it('shows search input and cashier dropdown', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: [], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByRole('combobox')).toBeInTheDocument();
    });
    const searchInputs = screen.getAllByRole('textbox');
    expect(searchInputs.length).toBeGreaterThanOrEqual(1);
  });

  it('shows export CSV button', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: [], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Export CSV')).toBeInTheDocument();
    });
  });

  it('exports per-line cost and margin columns to CSV', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleLineMargins.mockResolvedValue([
      {
        sale_line_id: 'line-1', sku: 'SKU-001', name: 'Widget', qty: 2,
        unit_price_minor: 25000, line_total_minor: 50000,
        unit_cost_minor: 15000, margin_minor: 20000, currency: 'IDR', margin_percent: 40,
      },
    ]);
    const createUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:fake');
    const revokeUrl = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getByText('Export CSV')).toBeInTheDocument());
    await user.click(screen.getByRole('button', { name: 'Export CSV' }));
    await waitFor(() => expect(clickSpy).toHaveBeenCalled());
    const blob = createUrl.mock.calls[0]![0] as Blob;
    // jsdom's Blob lacks .text() — read via FileReader.
    const text = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsText(blob);
    });
    // Per-line headers, escaped by the shared RFC 4180 rules: a cell with nothing to
    // escape is NOT quoted, so the header line stays plain.
    expect(text).toContain('Cashier,SKU,Product,Qty,Unit Price,Unit Cost,Line Margin,Margin %');
    // Per-line row: sale context + cost/margin (HPP 15000 IDR, margin 40%). None of
    // these contain a comma or a quote, so none of them is quoted either — the only
    // quoted cell is the locale-formatted date.
    expect(text).toContain(',Alice,SKU-001,Widget,2,Rp 25.000,Rp 15.000,Rp 20.000,40.0%');
    // The date cell is `formatStoreTimestamp(createdAt, storeTz, numLocale)` — the STORE's
    // wall clock at the active Fluent locale, never the device's. Deriving it with a bare
    // toLocaleString() still read the DEVICE zone: 5:00:00 PM on a +07:00 dev box, 10:00:00 AM
    // on the UTC CI runner, while the cell stayed 5:00:00 PM in both. So the expectation runs
    // the helper with the zone this file mocks ('+07:00').
    const expectedDate = formatStoreTimestamp(sampleSales[0]!.createdAt, '+07:00', 'en-US');
    expect(text).toContain(`"${expectedDate}"`);
    createUrl.mockRestore();
    revokeUrl.mockRestore();
    clickSpy.mockRestore();
  });

// ── CSV escaping ──────────────────────────────────────────────
  // The export used to quote every cell by hand (\`\`\`"${c}"\`\`\`) without doubling the
  // quotes inside it. A product name carrying an inch mark ("Monitor 24\" FHD") and a
  // cashier whose display name starts with "=" both reached the file verbatim, so one
  // closed the cell early and shifted every later column of that row, and the other was
  // evaluated as a formula by Excel / Sheets (OWASP CSV injection). The repo already
  // has the correct escaper — ui/src/features/reports/csv.ts escapeCsvField, used by
  // SalesReportScreen with a comment naming exactly this class.
  it('escapes quotes and formula characters so one name cannot shift a CSV row', async () => {
    const user = userEvent.setup();
    mockListStaff.mockResolvedValue([
      { id: 'user-1', display_name: '=HYPERLINK("http://x","click")' },
    ]);
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleLineMargins.mockResolvedValue([
      {
        sale_line_id: 'line-1', sku: 'MON-24', name: 'Monitor 24" FHD', qty: 1,
        unit_price_minor: 50000, line_total_minor: 50000,
        unit_cost_minor: 40000, margin_minor: 10000, currency: 'IDR', margin_percent: 20,
      },
    ]);
    const createUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:fake');
    const revokeUrl = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getByText('Export CSV')).toBeInTheDocument());
    await user.click(screen.getByRole('button', { name: 'Export CSV' }));
    await waitFor(() => expect(clickSpy).toHaveBeenCalled());
    const blob = createUrl.mock.calls[0]![0] as Blob;
    const text = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsText(blob);
    });

    // The inch mark is DOUBLED inside the quoted cell, not left to close it.
    expect(text).toContain('"Monitor 24"" FHD"');
    expect(text).not.toContain('"Monitor 24" FHD"');
    // The cashier's leading "=" is neutralised so a spreadsheet treats it as text.
    expect(text).toContain("'=HYPERLINK(");
    // And the row still has exactly as many cells as the header line: parse it the
    // way a reader does, honouring quoted fields.
    const rows = parseCsvRows(text.replace(/^\uFEFF/, ''));
    expect(rows).toHaveLength(2);
    expect(rows[1]).toHaveLength(rows[0]!.length);
    expect(rows[1]![rows[0]!.indexOf('Product')]).toBe('Monitor 24" FHD');
    // The parser sees the neutralising single quote, i.e. the spreadsheet will read
    // this cell as text rather than as a formula.
    expect(rows[1]![rows[0]!.indexOf('Cashier')]).toBe('\'=HYPERLINK("http://x","click")');
    createUrl.mockRestore();
    revokeUrl.mockRestore();
    clickSpy.mockRestore();
  });

  // ── Detail modal ─────────────────────────────────────────────

  it('opens detail modal when View is clicked', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      const viewBtns = screen.getAllByText('View');
      expect(viewBtns.length).toBeGreaterThan(0);
    });

    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      expect(screen.getByText('Sale Detail')).toBeInTheDocument();
      expect(screen.getByText('Line Items')).toBeInTheDocument();
    });
  });

  it('opens detail modal when row is tapped directly (touch-first ergonomics)', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      const rows = container.querySelectorAll('.sales-history-row-wrap');
      expect(rows.length).toBeGreaterThan(0);
    });

    const firstRow = container.querySelector('.sales-history-row-wrap')!;
    await user.click(firstRow);

    await waitFor(() => {
      expect(screen.getByText('Sale Detail')).toBeInTheDocument();
      expect(screen.getByText('Line Items')).toBeInTheDocument();
    });
  });

  // ── The KEYBOARD path, which none of the cases above covered ──────────
  //
  // Every detail-modal case here opens the panel by CLICK. Escape is the path an
  // operator uses at a till, and it is a DIFFERENT code path: the panel is closed by
  // `useFocusTrap`'s document listener (`useExitAnimation` -> `requestClose`), not by
  // the click handler. Measured 2026-10-18: this screen's three focus-trapped
  // overlays had ZERO Escape coverage, so nothing pinned that Escape dismisses the
  // overlay rather than the screen behind it.
  //
  // The bug that shape produced one layer up is real and recent: `PosScreen`'s Escape
  // cascade is registered on `document` before the panel's trap, so it used to close
  // the WHOLE screen along with the panel (see `restaurant-tables-toolbar.spec.ts`).
  // `PosScreen` now stands down whenever `isAnyAriaModalOpen()`, and this case is what
  // pins the resulting behaviour for Sales History.
  it('closes the detail modal on Escape without leaving the screen', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);
    await waitFor(() => {
      expect(screen.getByText('Sale Detail')).toBeInTheDocument();
    });

    fireEvent.keyDown(document.body, { key: 'Escape' });

    // The PANEL goes.
    await waitFor(() => {
      expect(screen.queryByText('Sale Detail')).toBeNull();
    });
    // And the SCREEN STAYS — still showing the rows it was showing before.
    expect(
      screen.getAllByText('View').length,
      'Escape must dismiss the overlay, not navigate away from the screen',
    ).toBeGreaterThan(0);
  });
  it('voids once for a double click on Confirm while the first is in flight', async () => {
    // `void_sale` compare-and-sets on `status = 'active'` (sales_lifecycle.rs:903-914), so the
    // replay is REFUSED and the catch reports `sales-history-void-error`: "failed to void" over
    // a sale that was voided. The overlay closes on success, so the cashier sees the row gone
    // AND an error telling them it did not work.
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    let releaseVoid: ((v: unknown) => void) | undefined;
    mockVoidSale.mockImplementation(
      () => new Promise((resolve) => { releaseVoid = resolve; }),
    );
    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0);
    });

    const row = container.querySelector('.sales-history-row-wrap') as HTMLElement;
    fireEvent.touchStart(row, { touches: [{ clientX: 200, clientY: 10 }] });
    fireEvent.touchEnd(row, { changedTouches: [{ clientX: 40, clientY: 10 }] });
    await user.click(await screen.findByText('Void'));

    const confirmBtn = await screen.findByRole('button', { name: /confirm/i });
    // fireEvent inside one act(): userEvent awaits its own act(), which flushes the pending
    // chain so the first void would have settled and the clicks would never overlap. The
    // disabled flag React set is dropped for the second click so the ref is measured.
    await act(async () => {
      fireEvent.click(confirmBtn);
      confirmBtn.removeAttribute('disabled');
      fireEvent.click(confirmBtn);
    });

    expect(
      mockVoidSale.mock.calls.length,
      'a double click on Confirm sent the void twice; the CAS refuses the replay and the ' +
        'operator is told the void failed over a sale that was voided',
    ).toBe(1);

    releaseVoid?.({});
  });

  // ── The VOID overlay is a SEPARATE overlay from the detail panel ──────
  //
  // It is reached by SWIPING a row left (`SwipeableOrderRow` -> `useSwipe` ->
  // `onSwipeLeft` sets `revealed`), not by tapping, so none of the detail-modal cases
  // exercise it. Its own trap (`voidPanelRef`) is a second instance of the same
  // pattern, and round 191 pinned only the DETAIL one — do not assume that case covers
  // this. Measured 2026-10-18: the E2E probe could not find the Void affordance at all
  // because it lives behind a swipe, which is why this is a unit case.
  it('closes the VOID overlay on Escape without leaving the screen', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(container.querySelectorAll('.sales-history-row-wrap').length).toBeGreaterThan(0);
    });

    // Swipe the first row LEFT to reveal its actions. `useSwipe` reads clientX from
    // the touch payload, so start/finish must be supplied explicitly.
    const row = container.querySelector('.sales-history-row-wrap') as HTMLElement;
    fireEvent.touchStart(row, { touches: [{ clientX: 200, clientY: 10 }] });
    fireEvent.touchEnd(row, { changedTouches: [{ clientX: 40, clientY: 10 }] });

    const voidBtn = await screen.findByText('Void');
    await user.click(voidBtn);

    // The overlay is up: it is an ARIA modal, which is the predicate PosScreen uses.
    await waitFor(() => {
      expect(container.querySelectorAll('[aria-modal="true"]').length).toBeGreaterThan(0);
    });

    fireEvent.keyDown(document.body, { key: 'Escape' });

    // The OVERLAY goes…
    await waitFor(() => {
      expect(container.querySelectorAll('[aria-modal="true"]').length).toBe(0);
    });
    // …and the SCREEN STAYS: the rows are still there.
    expect(
      container.querySelectorAll('.sales-history-row-wrap').length,
      'Escape must dismiss the void overlay, not navigate away from the screen',
    ).toBeGreaterThan(0);
  });
  it('renders line items with course and modifier choices in detail modal', async () => {
    const user = userEvent.setup();
    const detailWithModifiers = {
      ...sampleDetail,
      lines: [
        {
          ...sampleDetail.lines[0]!,
          id: 'line-m1',
          sku: 'STEAK-01',
          qty: 1,
          unit_price: { minor_units: 120000, currency: 'IDR' },
          line_total: { minor_units: 120000, currency: 'IDR' },
          course: 'main',
          modifiers_json: JSON.stringify([
            { name: 'Doneness', choice: 'Medium Rare' },
            { name: 'Sauce', choice: 'Mushroom' },
          ]),
        },
      ],
    };
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(detailWithModifiers);
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => expect(screen.getAllByText('View').length).toBeGreaterThan(0));
    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      expect(screen.getByText('STEAK-01')).toBeInTheDocument();
      expect(screen.getByText('main')).toBeInTheDocument();
      expect(screen.getByText('Medium Rare')).toBeInTheDocument();
      expect(screen.getByText('Mushroom')).toBeInTheDocument();
    });
  });

  it('shows line items in detail modal', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });

    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      // The SaleLine wire carries no product name; SKU is the identifier.
      expect(screen.getByText('SKU-001')).toBeInTheDocument();
    });
  });

  it('shows cost and margin columns when the margin report loads', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([
      {
        sale_line_id: 'line-1', sku: 'SKU-001', name: 'Widget', qty: 2,
        unit_price_minor: 25000, line_total_minor: 50000,
        unit_cost_minor: 15000, margin_minor: 20000, currency: 'IDR', margin_percent: 40,
      },
    ]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      expect(screen.getByText('Cost')).toBeInTheDocument();
      expect(screen.getByText('Margin')).toBeInTheDocument();
      expect(screen.getByText('40.0%')).toBeInTheDocument();
    });
    // HPP of 15000 IDR renders as Rp 15.000 (id-ID locale).
    expect(screen.getByText('Rp 15.000')).toBeInTheDocument();
  });

  it('keeps every line-items row the same width as its header', async () => {
    const user = userEvent.setup();
    const unreadMarginDetail = {
      ...sampleDetail,
      lines: [
        { ...sampleDetail.lines[0]!, id: 'line-1' },
        {
          ...sampleDetail.lines[0]!,
          id: 'line-2',
          sku: 'SKU-002',
          qty: 1,
          unit_price: { minor_units: 10000, currency: 'IDR' },
          line_total: { minor_units: 10000, currency: 'IDR' },
          line_position: 2,
        },
      ],
    };
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(unreadMarginDetail);
    mockListRefunds.mockResolvedValue([]);
    // Only the FIRST line has a margin read — the second must still fill all
    // three margin columns with dashes instead of shifting the row left.
    mockGetSaleLineMargins.mockResolvedValue([
      {
        sale_line_id: 'line-1', sku: 'SKU-001', name: 'Widget', qty: 2,
        unit_price_minor: 25000, line_total_minor: 50000,
        unit_cost_minor: 15000, margin_minor: 20000, currency: 'IDR', margin_percent: 40,
      },
    ]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);
    await waitFor(() => {
      expect(screen.getByText('SKU-002')).toBeInTheDocument();
    });

    const table = document.querySelector('.sales-history-lines-table')!;
    const headCells = table.querySelectorAll('thead tr th').length;
    const rows = table.querySelectorAll('tbody tr');
    expect(headCells).toBeGreaterThan(0);
    rows.forEach((row) => {
      expect(row.querySelectorAll('td').length).toBe(headCells);
    });
    // Untaxed sale: the header carries no Tax column, so no row paints a
    // trailing em-dash cell for one.
    expect([...table.querySelectorAll('thead th')].map((th) => th.textContent)).not.toContain('Tax');
  });

  // ── F2-7: the estimated-stamp badge ─────────────────────────────────
  it('shows the estimated badge on a sale stamped as tax-estimated', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    // The core-authored stamp shape (F2-5): client claim + core-verified delta.
    mockGetSaleScoped.mockResolvedValue({
      ...sampleDetail,
      taxTotal: { minor_units: 1200, currency: 'IDR' },
      taxEstimateNote: '{"estimated":true,"claim":1200,"verified":1180,"delta":-20}',
    });
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      expect(screen.getByText('Estimated')).toBeInTheDocument();
    });
  });

  it('shows no estimated badge when the sale is unstamped or live-computed', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    // Plain detail (no taxEstimateNote at all — the pre-F2-6 wire shape).
    mockGetSaleScoped.mockResolvedValue({
      ...sampleDetail,
      // Positive tax so the tax row (and thus the badge slot) renders — the
      // badge's absence is then the stamp logic's doing, not the row's.
      taxTotal: { minor_units: 1200, currency: 'IDR' },
    });
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      // Detail is open (the total renders as the formatMoney id-ID shape;
      // the list row carries the same figure, so assert on ANY instance).
      expect(screen.getAllByText('Rp 50.000').length).toBeGreaterThan(0);
    });
    expect(screen.queryByText('Estimated')).not.toBeInTheDocument();
  });

  it('shows a negative margin in red for loss-leader lines', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([
      {
        sale_line_id: 'line-1', sku: 'SKU-001', name: 'Widget', qty: 2,
        unit_price_minor: 25000, line_total_minor: 50000,
        unit_cost_minor: 30000, margin_minor: -10000, currency: 'IDR', margin_percent: -20,
      },
    ]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      expect(screen.getByText('-20.0%')).toBeInTheDocument();
    });
    const negMargin = screen.getByText('-20.0%');
    expect(negMargin.className).toContain('sales-history-cell-negative');
  });

  it('shows Reprint Receipt and Refund buttons in detail', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });

    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      expect(screen.getByText('Reprint Receipt')).toBeInTheDocument();
      expect(screen.getByText('Refund')).toBeInTheDocument();
    });
  });

  // ── Refund modal ─────────────────────────────────────────────

  it('opens refund modal when Refund is clicked in detail', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);

    await waitFor(() => {
      expect(screen.getByText('Refund')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Refund'));

    await waitFor(() => {
      expect(screen.getByRole('dialog', { name: /refund-modal/i })).toBeInTheDocument();
    });
  });

  // ── The already-refunded badge ─────────────────────────────────
  // The badge is a STATUS label beside the grand total; refund-title is the modal's
  // title ("Process Refund"), so wiring the badge to that key told the operator to
  // perform the very action the badge exists to warn about. Pinned on the RESOLVED
  // string, because the defect was the key -> string mapping, not a missing key.
  it('labels the already-refunded badge as a refund status, not as the refund action', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([{
      id: 'refund-1', sale_id: sampleDetail.id,
      total: { minor_units: 12000, currency: 'IDR' },
      reason: 'Damaged', note: '', processed_by: 'user-1',
      created_at: '2026-07-07T12:00:00.000Z', lines: [],
    }]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);
    await waitFor(() => {
      expect(screen.getByText('Previous Refunds')).toBeInTheDocument();
    });

    // Primary: the badge must not resolve to the modal's title.
    expect(screen.queryByText('Process Refund')).toBeNull();
    // And it must positively say the status it is warning about.
    expect(screen.getByText('Refunded')).toBeInTheDocument();
  });

  // ADR #7: a screen holding a session token must read through the scoped command so the store is
  // resolved from the session. This screen already applies the pattern to listStaffScoped two lines
  // from where it forgets it on listSales (see load(), SalesHistoryScreen.tsx:211-216), and reads
  // sale detail through the ambient getSale. The asymmetry inside a single Promise.all is what makes
  // the omission a slip rather than a policy.
    // ── Statutory invoice (e-Faktur) ─────────────────────────────
  //
  // The same defect round 148 fixed in PaymentModal (the receipt surface). This screen's
  // `handleIssueTaxInvoice` sets `issuingInvoice` and awaits with no ref guard, so the
  // second tap of a real double tap still reaches the handler.
  //
  // The backend does not fully absorb it: `issue_tax_invoice_for_sale` is idempotent ONCE A
  // NUMBER IS WRITTEN -- it reads `sales.statutory_number` and returns the existing value when
  // it already carries the series prefix (crates/kasirmu-core/src/db/fiscal.rs:572-587). But
  // that column is set by the SAME transaction, so two issues in one tick both read NULL and
  // both fall through to `claim_statutory_number_for_sale`, an atomic
  // `UPDATE document_number_sequences ... RETURNING` (fiscal.rs:438-455). The statutory
  // sequence advances TWICE: a gap or duplicate in a legally numbered series.
  it('issues a tax invoice once for a double tap on the detail panel', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockListStaff.mockResolvedValue([]);
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleStatutoryNumberScoped.mockResolvedValue(null);
    let releaseIssue: ((v: string) => void) | undefined;
    const held = new Promise<string>((resolve) => { releaseIssue = resolve; });
    mockIssueTaxInvoiceScoped.mockImplementation(() => held as never);

    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);

    const issueBtn = await screen.findByRole('button', { name: /issue tax invoice/i });
    // Both taps in ONE batch: a real double tap dispatches twice before React can
    // commit `issuingInvoice` and disable the button (round 148's shape).
    await act(async () => {
      fireEvent.click(issueBtn);
      issueBtn.removeAttribute('disabled');
      fireEvent.click(issueBtn);
    });

    expect(
      mockIssueTaxInvoiceScoped.mock.calls.length,
      'a second tap re-issued the invoice; both calls pass the idempotency read before ' +
        'either commits, so the statutory sequence advances twice for one sale',
    ).toBe(1);

    releaseIssue?.('010000000000001');
    await act(async () => { await held; });
  });
describe('ADR #7: reads are session-scoped when a workspace token exists', () => {
    beforeEach(() => {
      mockListSalesScoped.mockClear();
      mockGetSaleScoped.mockClear();
    });

    it('loads the list through list_sales_scoped, not the ambient list_sales', async () => {
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(mockListSalesScoped).toHaveBeenCalledWith('session-1', 500);
      });
    });

    it('opens sale detail through get_sale_scoped', async () => {
      const user = userEvent.setup();
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      mockGetSaleScoped.mockResolvedValue(sampleDetail);
      mockListRefunds.mockResolvedValue([]);
      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(screen.getAllByText('View').length).toBeGreaterThan(0);
      });
      await user.click(screen.getAllByText('View')[0]!);
      await waitFor(() => {
        // The token is asserted exactly -- that is what the case is about. The id is matched
        // loosely because the screen sorts by date, so the first rendered row is not
        // sampleSales[0]; pinning the id would test the sort order, not the scoping.
        expect(mockGetSaleScoped).toHaveBeenCalledWith(
          'session-1',
          expect.stringMatching(/^sale-00\d-/),
        );
      });
    });
  });

  describe('Phase 6: e-Faktur integration (DJP Coretax / PER-11/PJ/2025)', () => {
    it('renders e-Faktur badge on sales list item with fakturPajak', async () => {
      const salesWithFp = [
        {
          ...sampleSales[0],
          fakturPajak: '01002600000000123',
        },
      ];
      mockListSalesScoped.mockResolvedValue({ sales: salesWithFp, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(screen.getByText('e-Faktur')).toBeInTheDocument();
      });
    });

    it('displays e-Faktur compliance info and creates faktur pengganti', async () => {
      const user = userEvent.setup();
      const fpDetail = {
        ...sampleDetail,
        fakturPajak: {
          nsfp: '2600000000123',
          kodeTransaksi: '01',
          status: '00',
          formatted: '01002600000000123',
        },
      };
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      mockGetSaleScoped.mockResolvedValue(fpDetail);
      mockListRefunds.mockResolvedValue([]);
      mockCreateFakturPenggantiScoped.mockResolvedValue({
        nsfp: '2600000000123',
        kodeTransaksi: '01',
        status: '01',
        formatted: '01012600000000123',
      });

      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(screen.getAllByText('View').length).toBeGreaterThan(0);
      });
      await user.click(screen.getAllByText('View')[0]!);

      await waitFor(() => {
        expect(screen.getByText('01002600000000123')).toBeInTheDocument();
        expect(screen.getByText('Normal')).toBeInTheDocument();
        expect(screen.getByText('Create Faktur Pengganti')).toBeInTheDocument();
      });

      await user.click(screen.getByText('Create Faktur Pengganti'));
      await waitFor(() => {
        expect(mockCreateFakturPenggantiScoped).toHaveBeenCalledWith('session-1', sampleDetail.id);
      });
    });

    it('offers no e-Faktur write on a sale that never settled', async () => {
      const user = userEvent.setup();
      // A manager holds sales:process (stamp + pengganti) and sales:void, so the only
      // thing that can hide the write actions below is the sale's own status.
      mockIsManager.current = true;
      mockPermissions.current = ['sales:process', 'sales:view', 'sales:void'];
      const voidedDetail = { ...sampleDetail, status: 'voided' };
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      mockGetSaleScoped.mockResolvedValue(voidedDetail);
      mockListRefunds.mockResolvedValue([]);

      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(screen.getAllByText('View').length).toBeGreaterThan(0);
      });
      await user.click(screen.getAllByText('View')[0]!);

      await waitFor(() => {
        expect(screen.getByText('Sale Detail')).toBeInTheDocument();
      });
      // The section still explains the state...
      expect(screen.getByText('Belum ada e-Faktur (Unstamped)')).toBeInTheDocument();
      // ...but a voided sale cannot take an NSFP: the number is issued for a taxable
      // supply, and the core refuses any status but completed. Offering a button that
      // always fails is the defect this pins.
      expect(screen.queryByText('Input e-Faktur NSFP')).toBeNull();
    });

    // A double tap on Create Faktur Pengganti must not burn TWO revisions.
    //
    // This is NOT a duplicate-row defect and it is not refused by the backend. A pengganti
    // is a deliberate INCREMENT: `create_faktur_pengganti` reads the stored status, refuses
    // at `MAX_PENGGANTI_STATUS`, and writes `current_status + 1`
    // (crates/kasirmu-core/src/db/faktur_pajak.rs:278-300). Its own test drives two calls in a
    // row on purpose and asserts 00 -> 01 -> 02 (faktur_pajak_tests.rs:195-205), so the
    // backend cannot tell an intentional second revision from an accidental one.
    //
    // The consequence is different from every other case in this class: the NSFP is preserved
    // and no row is duplicated, but the STATUS CODE is a finite sequential slot in a legally
    // numbered series, and it only ever moves FORWARD. One extra tap permanently advances a
    // sale's revision to 02 with no revision 01 ever intended -- and there is no way back,
    // because there is no decrement path.
    //
    // The handler sets `penggantiLoading` and awaits with no ref guard, so a real double tap
    // (two dispatches in one task) reaches the write twice (round 148's shape).
    it('creates one faktur pengganti for a double tap while the first is in flight', async () => {
      const fpDetail = {
        ...sampleDetail,
        fakturPajak: {
          nsfp: '2600000000123', kodeTransaksi: '01', status: '00',
          formatted: '01002600000000123',
        },
      };
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      mockGetSaleScoped.mockResolvedValue(fpDetail);
      mockListRefunds.mockResolvedValue([]);
      let releasePengganti: ((v: unknown) => void) | undefined;
      const held = new Promise((resolve) => { releasePengganti = resolve; });
      mockCreateFakturPenggantiScoped.mockImplementation(() => held as never);

      const user = userEvent.setup();
      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(screen.getAllByText('View').length).toBeGreaterThan(0);
      });
      await user.click(screen.getAllByText('View')[0]!);

      const penggantiBtn = await screen.findByText('Create Faktur Pengganti');
      await act(async () => {
        fireEvent.click(penggantiBtn);
        penggantiBtn.removeAttribute('disabled');
        fireEvent.click(penggantiBtn);
      });

      expect(
        mockCreateFakturPenggantiScoped.mock.calls.length,
        'a second tap advanced the sale revision again; the status code only ever ' +
          'increments, so one extra tap permanently moves this sale to status 02 with no ' +
          'revision 01 ever intended, and no path back',
      ).toBe(1);

      releasePengganti?.({
        nsfp: '2600000000123', kodeTransaksi: '01', status: '01',
        formatted: '01012600000000123',
      });
      await act(async () => { await held; });
    });
    it('lets STAFF create a pengganti but not void — the two actions need different permissions', async () => {
      // The two role-gated actions on this screen are NOT the same gate:
      //
      //   void      -> `sales:void`     (kasirmu-bridge/src/void.rs, `void_sale_scoped`)
      //   pengganti -> `sales:process`  (kasirmu-bridge/src/history.rs, `create_faktur_pengganti_scoped`)
      //
      // The STAFF preset holds `sales:process` and NOT `sales:void`, and its own
      // description says so: "Checkout-operations role — processes sales… No management
      // access" (the STAFF preset in rbac_presets.rs). Both were gated on `isManager`, so Staff were
      // shown a working pengganti action HIDDEN from them — a capability removed from the
      // people the backend authorises, which is the mirror image of the usual
      // enabled-button-that-errors bug.
      // The ROLE is a cashier and the GRANTS are the Staff preset. Both matter: with
      // `isManager` true the case would pass against the OLD role gate too, and would
      // therefore prove nothing about the permission.
      mockIsManager.current = false;
      mockPermissions.current = ['sales:process', 'sales:view', 'payments:settle'];
      const user = userEvent.setup();
      const fpDetail = {
        ...sampleDetail,
        fakturPajak: { nsfp: '2600000000123', kodeTransaksi: '01', status: '00', formatted: '01002600000000123' },
      };
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      mockGetSaleScoped.mockResolvedValue(fpDetail);
      mockListRefunds.mockResolvedValue([]);

      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(screen.getAllByText('View').length).toBeGreaterThan(0);
      });
      await user.click(screen.getAllByText('View')[0]!);

      // The pengganti action IS offered: Staff hold `sales:process`.
      await waitFor(() => {
        expect(screen.getByText('Create Faktur Pengganti')).toBeInTheDocument();
      });

      // The void affordance is NOT: it needs `sales:void`, which Staff lack. The row
      // reveals it on swipe, and `canVoid` gates the reveal itself.
      expect(screen.queryByText('Void')).toBeNull();
    });

    // ── The STAMP overlay is the THIRD focus-trapped overlay on this screen ─
  //
  // It is opened from INSIDE the detail panel ('Input e-Faktur NSFP'), so it is a
  // second-level overlay: the trap that must own Escape at that moment is
  // `stampPanelRef`, not `detailPanelRef`. Rounds 191 and 192 pinned DETAIL and VOID;
  // this is the last of the three, and the only one whose trigger lives behind another
  // overlay — which is why it needed its own case rather than being assumed covered.
  //
  // Asserting the screen survives as well as the overlay leaving is the half that
  // discriminates: the bug this class produces is a dismissal that ALSO navigates away
  // (see `restaurant-tables-toolbar.spec.ts`).
  // One Escape must dismiss ONE overlay. Both traps are active while the stamp
  // dialog sits over the sale-detail dialog, and each attaches its own document
  // keydown listener, so an unguarded handler closed BOTH — the cashier pressed
  // Escape once and lost the detail view behind it too (measured: 2 dialogs
  // open, Escape, 0 dialogs left).
  it('closes only the innermost overlay on a single Escape', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockListStaff.mockResolvedValue([]);
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => expect(screen.getAllByText('View').length).toBeGreaterThan(0));
    await user.click(screen.getAllByText('View')[0]!);
    await waitFor(() => expect(screen.getByText('Input e-Faktur NSFP')).toBeInTheDocument());
    await user.click(screen.getByText('Input e-Faktur NSFP'));
    expect(screen.getByText('Input e-Faktur NSFP (DJP Coretax)')).toBeInTheDocument();
    expect(container.querySelectorAll('[role="dialog"]').length).toBe(2);

    fireEvent.keyDown(document.body, { key: 'Escape' });

    // The stamp overlay goes…
    await waitFor(() => {
      expect(screen.queryByText('Input e-Faktur NSFP (DJP Coretax)')).toBeNull();
    });
    // …and the DETAIL overlay it was opened from is still there.
    expect(screen.getByText('Input e-Faktur NSFP')).toBeInTheDocument();
    expect(container.querySelectorAll('[role="dialog"]').length).toBe(1);
  });

  it('closes the e-Faktur STAMP overlay on Escape without leaving the screen', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockListStaff.mockResolvedValue([]);
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);
    await waitFor(() => {
      expect(screen.getByText('Input e-Faktur NSFP')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Input e-Faktur NSFP'));
    expect(screen.getByText('Input e-Faktur NSFP (DJP Coretax)')).toBeInTheDocument();

    fireEvent.keyDown(document.body, { key: 'Escape' });

    // The STAMP overlay goes…
    await waitFor(() => {
      expect(screen.queryByText('Input e-Faktur NSFP (DJP Coretax)')).toBeNull();
    });
    // …and the SCREEN STAYS: its rows are still rendered.
    expect(
      container.querySelectorAll('.sales-history-row-wrap').length,
      'Escape must dismiss the stamp overlay, not navigate away from the screen',
    ).toBeGreaterThan(0);
  });
  it('stamps e-Faktur NSFP on unstamped sale', async () => {
      const user = userEvent.setup();
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      mockGetSaleScoped.mockResolvedValue(sampleDetail);
      mockListRefunds.mockResolvedValue([]);
      mockStampFakturPajakScoped.mockResolvedValue({
        nsfp: '2600000000999',
        kodeTransaksi: '01',
        status: '00',
        formatted: '01002600000000999',
      });

      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => {
        expect(screen.getAllByText('View').length).toBeGreaterThan(0);
      });
      await user.click(screen.getAllByText('View')[0]!);

      await waitFor(() => {
        expect(screen.getByText('Belum ada e-Faktur (Unstamped)')).toBeInTheDocument();
        expect(screen.getByText('Input e-Faktur NSFP')).toBeInTheDocument();
      });

      await user.click(screen.getByText('Input e-Faktur NSFP'));
      expect(screen.getByText('Input e-Faktur NSFP (DJP Coretax)')).toBeInTheDocument();

      const nsfpInput = screen.getByLabelText('13-Digit NSFP');
      await user.type(nsfpInput, '2600000000999');

      await user.click(screen.getByRole('button', { name: 'Stamp e-Faktur' }));
      await waitFor(() => {
        expect(mockStampFakturPajakScoped).toHaveBeenCalledWith('session-1', {
          saleId: sampleDetail.id,
          nsfp: '2600000000999',
          kodeTransaksi: '01',
        });
      });
    });

    it('stamps ONCE when the Stamp button is double-tapped', async () => {
      // The NSFP + status code is a legally numbered field. A replay either re-reports a
      // refusal over a stamp that landed, or -- for a different nsfp typed while the first
      // is in flight -- writes a second statutory number. `stamping` is STATE, so both
      // taps in one tick read it as false.
      const user = userEvent.setup();
      mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
      mockListStaff.mockResolvedValue([]);
      mockGetSaleScoped.mockResolvedValue(sampleDetail);
      mockListRefunds.mockResolvedValue([]);
      let release: (() => void) | undefined;
      mockStampFakturPajakScoped.mockReturnValue(new Promise((res) => {
        release = () => res({ nsfp: '2600000000999', kodeTransaksi: '01', status: '00', formatted: '01002600000000999' });
      }));

      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => expect(screen.getAllByText('View').length).toBeGreaterThan(0));
      await user.click(screen.getAllByText('View')[0]!);
      await waitFor(() => expect(screen.getByText('Input e-Faktur NSFP')).toBeInTheDocument());
      await user.click(screen.getByText('Input e-Faktur NSFP'));
      await user.type(screen.getByLabelText('13-Digit NSFP'), '2600000000999');

      const stampBtn = screen.getByRole('button', { name: 'Stamp e-Faktur' });
      await act(async () => {
        fireEvent.click(stampBtn);
        fireEvent.click(stampBtn);
      });

      release?.();
      await waitFor(() => expect(mockStampFakturPajakScoped).toHaveBeenCalledTimes(1));
    });
  });

  // ── The refund read that did not answer ─────────────────────
  //
  // listRefundsScoped(...).catch(() => []) reported a FAILED read as "this sale
  // was never refunded". The empty case is not a harmless mistake here: it
  // hides the Refunded badge and the Previous Refunds section (the evidence), while
  // the Refund button -- gated on sale status and session, never on this list --
  // stays enabled. create_refund bounds a refund by the cumulative total already
  // refunded (crates/kasirmu-core/src/db/refunds.rs:366-385), so the attempt is
  // refused for a reason the operator cannot see on screen.

  /** Open the detail modal for the first sample sale. */
  async function openFirstSaleDetail(detail: typeof sampleDetail = sampleDetail) {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(detail);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);
    return user;
  }

  it('does not claim a sale was never refunded when the refund read failed', async () => {
    mockListRefunds.mockRejectedValue(new Error('invoke failed'));
    await openFirstSaleDetail();

    // Wait for the ARRIVING state, never for an absence: before the detail opens,
    // neither the badge nor the section is on screen either, so polling for their
    // absence would pass without exercising anything.
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Refunds for this sale could not be loaded',
      );
    });
    // The badge claim AND the evidence section must both be absent, not merely
    // accompanied by an error: each is gated on its own `!refundsUnknown`, so a
    // fix that removed only one of the two gates passes this line for the other.
    expect(screen.queryByText('Refunded')).not.toBeInTheDocument();
    expect(screen.queryByText('Previous Refunds')).not.toBeInTheDocument();
    // The action that would be refused for an invisible reason is not offered.
    expect(screen.queryByText('Refund')).not.toBeInTheDocument();
    // The detail itself still rendered -- only the refund read was unanswered.
    // (The total label is split across elements by its <Localized> wrapper, so the
    // footer action is the stable thing to anchor on.)
    expect(screen.getByRole('button', { name: /reprint/i })).toBeInTheDocument();
  });

  it('reprints the discount instead of printing SUBTOTAL above a smaller TOTAL', async () => {
    // RECEIPT-DISCOUNT-ROW-ABSENT-01. A reprint is the same customer document as the
    // original, and it was rebuilt from a read-back whose `subtotal` is the sum BEFORE
    // any discount (foundation/src/sales.rs:121-123). Printing 100 000 above 90 000
    // without the 10 000 in between is a receipt that does not add up.
    const discounted = {
      ...sampleDetail,
      subtotal: { minor_units: 100000, currency: 'IDR' },
      total: { minor_units: 90000, currency: 'IDR' },
      discountPercent: 10,
      discountLabel: 'Staff 10%',
      tipMinor: 0,
      serviceChargeMinor: 0,
    };
    mockPrintSalesReceipt.mockResolvedValue({ printed: true });
    mockListRefunds.mockResolvedValue([]);
    await openFirstSaleDetail(discounted);

    fireEvent.click(screen.getByRole('button', { name: /reprint/i }));

    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalled());
    const args = mockPrintSalesReceipt.mock.calls[0]![1] as {
      subtotal: { minorUnits: number };
      total: { minorUnits: number };
      discount?: { minorUnits: number };
    };
    expect(args.subtotal.minorUnits).toBe(100000);
    expect(args.total.minorUnits).toBe(90000);
    expect(args.discount).toEqual({ minorUnits: 10000, currency: 'IDR' });
  });
  it('reprints the tip and service charge that make up the total', async () => {
    // RECEIPT-TIP-SERVICE-ROW-ABSENT-01: total includes both, subtotal includes
    // neither, so a reprint of this sale printed SUBTOTAL 100 000 above
    // TOTAL 115 000 with no rows between them.
    const charged = {
      ...sampleDetail,
      subtotal: { minor_units: 100000, currency: 'IDR' },
      total: { minor_units: 115000, currency: 'IDR' },
      discountPercent: 0,
      tipMinor: 5000,
      serviceChargeMinor: 10000,
    };
    mockPrintSalesReceipt.mockResolvedValue({ printed: true });
    mockListRefunds.mockResolvedValue([]);
    await openFirstSaleDetail(charged);

    fireEvent.click(screen.getByRole('button', { name: /reprint/i }));

    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalled());
    const args = mockPrintSalesReceipt.mock.calls[0]![1] as {
      tip?: { minorUnits: number };
      serviceCharge?: { minorUnits: number };
      discount?: { minorUnits: number };
    };
    expect(args.discount).toBeUndefined();
    expect(args.tip).toEqual({ minorUnits: 5000, currency: 'IDR' });
    expect(args.serviceCharge).toEqual({ minorUnits: 10000, currency: 'IDR' });
  });
  // REPRINT-FABRICATES-TENDER-01 / ADR-74 D2 (interim, paper-only): the detail
  // DTO carries one paymentMethod string and no tender rows, so a split or
  // pay_later sale cannot prove its breakdown on a reprint. The copy must be
  // stamped REPRINT, omit the fabricated full-total tender row, and say the
  // payment details are unavailable on this copy. A single-tender sale keeps
  // its one row (and its change) exactly as before, stamp aside.
  it.each([
    ['split', 'split'],
    ['pay_later', 'pay_later'],
    ['legacy null method', null],
  ])('reprint of a %s sale omits the fabricated tender and stamps the copy', async (_label, paymentMethod) => {
    const detail = {
      ...sampleDetail,
      total: { minor_units: 47000, currency: 'IDR' },
      subtotal: { minor_units: 47000, currency: 'IDR' },
      paymentMethod,
      tenderedMinor: null,
      discountPercent: 0,
      tipMinor: 0,
      serviceChargeMinor: 0,
    };
    mockPrintSalesReceipt.mockResolvedValue({ printed: true });
    mockListRefunds.mockResolvedValue([]);
    await openFirstSaleDetail(detail as unknown as typeof sampleDetail);

    fireEvent.click(screen.getByRole('button', { name: /reprint/i }));

    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalled());
    const args = mockPrintSalesReceipt.mock.calls[0]![1] as {
      payments: unknown[];
      reprintStamp?: string;
      tendersUnavailableNote?: string;
    };
    expect(args.payments).toEqual([]);
    expect(args.reprintStamp).toBe('REPRINT');
    expect(args.tendersUnavailableNote).toBe('Payment details unavailable on this copy');
  });

  it('reprint of a single-tender cash sale keeps its tender row and change, stamped', async () => {
    const detail = {
      ...sampleDetail,
      discountPercent: 0,
      tipMinor: 0,
      serviceChargeMinor: 0,
    };
    mockPrintSalesReceipt.mockResolvedValue({ printed: true });
    mockListRefunds.mockResolvedValue([]);
    await openFirstSaleDetail(detail as unknown as typeof sampleDetail);

    fireEvent.click(screen.getByRole('button', { name: /reprint/i }));

    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalled());
    const args = mockPrintSalesReceipt.mock.calls[0]![1] as {
      payments: unknown[];
      reprintStamp?: string;
      tendersUnavailableNote?: string;
    };
    expect(args.payments).toEqual([
      {
        method: 'cash',
        amount: { minorUnits: 50000, currency: 'IDR' },
        change: { minorUnits: 50000, currency: 'IDR' },
      },
    ]);
    expect(args.reprintStamp).toBe('REPRINT');
    expect(args.tendersUnavailableNote).toBeUndefined();
  });

  it('reprint of a fully refunded sale stamps Refunded and prints no tender', async () => {
    // The sale status stays 'completed' after a refund, so without the
    // refunded stamp the copy read as a normal paid receipt for money that
    // was handed back. The detail itself carries refundedQtyByLine, so the
    // stamp does not depend on the separate refunds read having answered.
    const detail = { ...sampleDetail, refundedQtyByLine: { 'line-1': 2 } };
    mockPrintSalesReceipt.mockResolvedValue({ printed: true });
    mockListRefunds.mockResolvedValue([]);
    await openFirstSaleDetail(detail);

    fireEvent.click(screen.getByRole('button', { name: /reprint/i }));

    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalled());
    const args = mockPrintSalesReceipt.mock.calls[0]![1] as {
      payments: unknown[];
      reprintStamp?: string;
    };
    expect(args.payments).toEqual([]);
    expect(args.reprintStamp).toBe('REPRINT \u2014 Refunded');
  });

  it('does not offer a refund once every unit has been refunded', async () => {
    // REFUND-ACTION-ALWAYS-OFFERED-01: the action was gated only on the refund read
    // having answered, so a sale refunded in full still offered "Refund" and the
    // click could only end in a server refusal.
    mockListRefunds.mockResolvedValue([
      {
        id: 'refund-1',
        sale_id: sampleDetail.id,
        total: { minor_units: 50000, currency: 'IDR' },
        reason: 'everything back',
        note: '',
        processed_by: 'user-1',
        created_at: '2026-07-07T11:00:00.000Z',
        lines: [
          {
            id: 'refund-line-1',
            refund_id: 'refund-1',
            sale_line_id: 'line-1',
            sku: 'SKU-001',
            qty: 2,
            unit_price: { minor_units: 25000, currency: 'IDR' },
            line_total: { minor_units: 50000, currency: 'IDR' },
            created_at: '2026-07-07T11:00:00.000Z',
          },
        ],
      },
    ]);
    await openFirstSaleDetail();

    await waitFor(() => {
      expect(screen.getByText('Refunded')).toBeInTheDocument();
    });
    expect(screen.queryByText('Refund')).not.toBeInTheDocument();
    // The detail still offers the other actions.
    expect(screen.getByRole('button', { name: /reprint/i })).toBeInTheDocument();
  });

  it('offers the refund action again once a retry answers with no refunds', async () => {
    mockListRefunds.mockRejectedValue(new Error('invoke failed'));
    const user = await openFirstSaleDetail();

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Refunds for this sale could not be loaded',
      );
    });

    // The retry succeeds and answers [] -- a real answer now, not a swallowed throw.
    mockListRefunds.mockResolvedValue([]);
    await user.click(screen.getByRole('button', { name: 'Retry' }));

    await waitFor(() => {
      expect(screen.getByText('Refund')).toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    // Absence becomes a fact only now: nothing was refunded, and a read said so.
    expect(screen.queryByText('Refunded')).not.toBeInTheDocument();
    expect(screen.queryByText('Previous Refunds')).not.toBeInTheDocument();
  });

  // ── A margin read that did not answer ────────────────────────────────
  //
  // getSaleLineMarginsScoped(...).catch(() => []) reported a FAILED read as
  // 'this sale has no line costs'. The Cost / Margin / Margin % columns are gated
  // on the LENGTH of that list, so a failed read deleted three columns of a
  // manager's profitability read in silence. The gap is not a formatting detail
  // either: query_sale_lines_with_margin prefers the per-line cost snapshot and
  // falls back to the product's CURRENT cost and then to 0
  // (crates/kasirmu-reporting/src/margin.rs:93), so a genuinely unknown cost is
  // itself a number that reads as a real one.

  const oneMargin = [{
    sale_line_id: 'line-1', sku: 'SKU-001', name: 'Widget', qty: 2,
    unit_price_minor: 25000, line_total_minor: 50000,
    unit_cost_minor: 15000, margin_minor: 20000, currency: 'IDR', margin_percent: 40,
  }];

  it('does not hide the margin columns silently when the margin read failed', async () => {
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockRejectedValue(new Error('invoke failed'));
    await openFirstSaleDetail();

    // Anchor on the ARRIVING alert, never on the absence of the columns: before
    // the detail opens the table has no columns either, so a poll for their
    // absence would pass without exercising anything.
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Cost and margin for this sale could not be loaded',
      );
    });
    // The columns stay gone -- a dash in a cost column would read as a cheaper
    // line -- but the absence is now named rather than implied.
    expect(screen.queryByText('Cost')).not.toBeInTheDocument();
    expect(screen.queryByText('Margin %')).not.toBeInTheDocument();
    // And only the margin read was unanswered: the detail itself is intact.
    expect(screen.getByText('SKU-001')).toBeInTheDocument();
  });

  // ── The SALE read itself, which was the one read settleRead never covered ──
  //
  // `openDetail` (:532-580) wraps getSale + refunds + margins in ONE Promise.all and
  // catches the lot with an empty body. The two SECONDARY reads are settled individually
  // through settleRead, so a failure in either is named on screen. The PRIMARY read was
  // not: when getSaleScoped rejects, the whole Promise.all rejects, the catch drops it,
  // `detail` stays null, and the modal's render guard (`detailExit.shouldRender && detail`,
  // :1626) draws nothing. The cashier taps a row and the drawer simply never opens -- no
  // skeleton, no message, nothing. Their next move is to tap it again.
  //
  // settle-read.ts's own doc lists SalesHistoryScreen as a consumer "-- the refunds of the
  // open sale ... then the sale's roster, then its per-line cost/margin report", and stops
  // short of the sale. This is that last read.
  it('opens the detail via settleRead so a FAILED sale read is not a dead tap', async () => {
    const source = readFileSync(
      resolve(__dirname, '../features/sales/SalesHistoryScreen.tsx'),
      'utf8',
    );
    // The contract, asserted at source because the behaviour is an ABSENCE (no modal, no
    // message) that a render assertion cannot distinguish from 'not opened yet'.
    expect(
      source,
      'the primary sale read must go through settleRead like its two siblings',
    ).toMatch(/settleRead\(\s*'sale'\s*,/);
    // And the failure must produce a message, not a dropped drawer.
    expect(source).toMatch(/sales-history-detail-load-failed/);
  });

  it('names the failure when the SALE read throws, and retries', async () => {
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([]);
    mockGetSaleScoped.mockRejectedValueOnce(new Error('invoke failed'));

    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('View').length).toBeGreaterThan(0);
    });
    await user.click(screen.getAllByText('View')[0]!);

    // A failed open must SAY so, on a surface that OUTLIVES the toast: the toast is
       // transient and the failure is not, so the persistent banner is the assertion that
       // matters — polling for a toast alone would pass and then leave the operator with
       // nothing.
    await waitFor(() => {
      expect(
        screen.getByTestId('sales-history-detail-load-failed'),
        'tapping a sale that failed to load said nothing',
      ).toBeInTheDocument();
    });

    // And the retry works: the second attempt answers, so the detail opens.
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    const retry = screen.queryByRole('button', { name: /retry/i });
    if (retry) await user.click(retry);
    else await user.click(screen.getAllByText('View')[0]!);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /reprint/i })).toBeInTheDocument();
    });
  });

  it('shows the margin columns again once a retry answers', async () => {
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockRejectedValueOnce(new Error('invoke failed'));
    const user = await openFirstSaleDetail();

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Cost and margin for this sale could not be loaded',
      );
    });

    mockGetSaleLineMargins.mockResolvedValue(oneMargin);
    await user.click(screen.getByRole('button', { name: 'Retry' }));

    await waitFor(() => {
      expect(screen.getByText('Cost')).toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByText('Rp 15.000')).toBeInTheDocument();
  });

  it('warns that an export dropped the cost and margin for the sales it could not read', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockGetSaleLineMargins.mockRejectedValue(new Error('invoke failed'));
    const createUrl = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:fake');
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => expect(screen.getByText('Export CSV')).toBeInTheDocument());
    await user.click(screen.getByRole('button', { name: 'Export CSV' }));

    // The file still lands -- the summary rows are worth having -- and the gap in
    // it is named, because a blank cost cell in a CSV reads as a cost of zero.
    await waitFor(() => expect(clickSpy).toHaveBeenCalled());
    await waitFor(() => {
      expect(screen.getByText(/Cost and margin could not be read for 1 sale/)).toBeInTheDocument();
    });
    createUrl.mockRestore();
    clickSpy.mockRestore();
  });

  // MUTATION 1: drop the dash. `staffUnknown` is set on every settled read, so the
  //   flag is the only thing separating 'the roster is empty' from 'we could not
  //   ask'. Expected: BOTH new cases fail -- the dash disappears, the roster recovers.
  // MUTATION 2: keep the flag but delete the ALERT. Restores the original
  //   `[]`-on-failure shape minus the naming: truncated ids return to the table and
  //   the filter reads as a single-cashier store with nothing on screen to say so.
  //   Expected: the first new case fails, because nothing announces the gap.
  // MUTATION 3: the alert without the dash. Proves the DASH is load-bearing, not
  //   just the alert -- the same question the refund and margin blocks answered here.
  //   Expected: the first new case fails on `user-1` being back on screen.

  // ── The roster read that did not answer ─────────────────────
  //
  // listStaffScoped(sessionToken).catch(() => []) reported a FAILED read as
  // 'this store has no other cashiers'. That is a claim about the WORLD, and one
  // list feeds three of them on this screen: the Cashier filter, every name in the
  // table, and the cashier column of the CSV export. A refused read is an EXPECTED
  // outcome, not a malfunction -- list_staff_scoped requires permissions::STAFF_READ
  // (crates/kasirmu-bridge/src/staff.rs:349), so a session allowed to read sales
  // history can still be refused the roster.

  it('says the roster is unknown instead of claiming a single-cashier store', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockListStaff.mockRejectedValue(new Error('permission denied'));
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    // Anchor on the ARRIVING alert, never on an absence: while `loading` is true
    // neither the alert nor the names are on screen, so a poll for their absence
    // would pass without exercising anything.
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Cashier names could not be loaded',
      );
    });
    // The name column must NOT be a truncated id: 'user-1'.slice(0, 8) is a
    // different string that looks like a real name, and it reaches the export too.
    expect(screen.queryByText('user-1')).not.toBeInTheDocument();
    expect(screen.queryByText('Alice')).not.toBeInTheDocument();
    // The sales themselves are unaffected -- only the roster read was unanswered.
    expect(screen.getAllByText('View').length).toBeGreaterThan(0);
  });

  it('names the cashiers again once a retry answers', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
    mockListStaff.mockRejectedValueOnce(new Error('permission denied'));
    mockListStaff.mockResolvedValue(sampleStaff);
    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Cashier names could not be loaded',
      );
    });

    await user.click(screen.getByRole('button', { name: 'Retry' }));

    await waitFor(() => {
      // Alice is on screen TWICE once the roster answers -- in the filter option
      // and in the table cell -- so anchor on the CELL, which is the claim under
      // test, rather than a bare getByText that throws on the second match.
      const cells = container.querySelectorAll('.sales-history-cell-cashier');
      expect(cells.length).toBeGreaterThan(0);
      expect(cells[0]!.textContent).toBe('Alice');
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    // The filter is populated again, not merely the table.
    expect(screen.getByRole('option', { name: 'Bob' })).toBeInTheDocument();
  });

  it('clears detail cache when kasirmu:trimMemory event is dispatched', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    const user = userEvent.setup();
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('sale-001…')).toBeInTheDocument();
    });

    const viewButtons = screen.getAllByRole('button', { name: /view/i });
    await user.click(viewButtons[0]!);

    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    });

    // Close detail dialog
    const closeButtons = screen.getAllByRole('button', { name: /close/i });
    await user.click(closeButtons[0]!);
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });

    // Dispatch memory trim event
    act(() => {
      window.dispatchEvent(new CustomEvent('kasirmu:trimMemory', { detail: { level: 80 } }));
    });

    // Re-opening succeeds cleanly
    await user.click(viewButtons[0]!);
    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    });
  });

  it('renders standard back button when onBack prop is provided and triggers callback', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    const onBack = vi.fn();
    const user = userEvent.setup();
    renderWithProvidersSync(<SalesHistoryScreen onBack={onBack} />, salesFtl, sharedFtl);

    const backBtn = await screen.findByTestId('sales-history-back-btn');
    expect(backBtn).toBeInTheDocument();
    expect(backBtn).toHaveAttribute('aria-label', 'Back');

    await user.click(backBtn);
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('omits its own title when the host header already shows it (hideTitle)', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen hideTitle />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('sale-001…')).toBeInTheDocument();
    });
    expect(screen.queryByRole('heading', { name: 'Sales History' })).toBeNull();
    expect(document.querySelector('.sales-history-header--toolbar')).not.toBeNull();
  });

  it('omits back button when onBack prop is not provided', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('sale-001…')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('sales-history-back-btn')).not.toBeInTheDocument();
  });

  it('renders search clear button when search query is entered and clears input on click', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    const user = userEvent.setup();
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('sale-001…')).toBeInTheDocument();
    });

    const searchInput = screen.getByPlaceholderText('Search sale ID, payment, cashier…');
    expect(screen.queryByTestId('sales-history-search-clear-btn')).not.toBeInTheDocument();

    await user.type(searchInput, 'sale-001');
    expect(searchInput).toHaveValue('sale-001');

    const clearSearchBtn = screen.getByTestId('sales-history-search-clear-btn');
    expect(clearSearchBtn).toBeInTheDocument();

    await user.click(clearSearchBtn);
    expect(searchInput).toHaveValue('');
    expect(screen.queryByTestId('sales-history-search-clear-btn')).not.toBeInTheDocument();
  });

  it('renders clear filters button when filter is active and resets all filters on click', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    const user = userEvent.setup();
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('sale-001…')).toBeInTheDocument();
    });

    expect(screen.queryByTestId('sales-history-clear-filters-btn')).not.toBeInTheDocument();

    // Activate a status filter
    const voidedChip = screen.getByRole('radio', { name: 'Voided' });
    await user.click(voidedChip);

    // Only sale-003 is voided
    expect(screen.getByText('sale-003…')).toBeInTheDocument();
    expect(screen.queryByText('sale-001…')).not.toBeInTheDocument();

    // Clear filters button should now be visible
    const clearFiltersBtn = screen.getByTestId('sales-history-clear-filters-btn');
    expect(clearFiltersBtn).toBeInTheDocument();

    await user.click(clearFiltersBtn);

    // All sales visible again, status reset to All, button hidden
    expect(screen.getByText('sale-001…')).toBeInTheDocument();
    expect(screen.getByText('sale-003…')).toBeInTheDocument();
    expect(screen.queryByTestId('sales-history-clear-filters-btn')).not.toBeInTheDocument();
  });

  it('opens sale detail when the entire table row is clicked', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    const user = userEvent.setup();
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('sale-001…')).toBeInTheDocument();
    });

    // Click the receipt cell itself rather than the View button
    const receiptCell = screen.getByText('sale-001…');
    await user.click(receiptCell);

    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    });
    expect(mockGetSaleScoped).toHaveBeenCalledWith('session-1', sampleSales[0]!.id);
  });

  it('renders complete financial breakdown in detail dialog including discount, service charge, and tip', async () => {
    const breakdownDetail = {
      ...sampleDetail,
      subtotal: { minor_units: 100000, currency: 'IDR' },
      total: { minor_units: 115000, currency: 'IDR' },
      taxTotal: { minor_units: 10000, currency: 'IDR' },
      discountLabel: 'VIP Promo',
      discountPercent: 10,
      serviceChargeMinor: 10000,
      tipMinor: 5000,
      tenderedMinor: 120000,
    };
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(breakdownDetail);
    mockListRefunds.mockResolvedValue([]);
    const user = userEvent.setup();
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('sale-001…')).toBeInTheDocument();
    });

    const receiptCell = screen.getByText('sale-001…');
    await user.click(receiptCell);

    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    });

    expect(screen.getByText(/subtotal/i)).toBeInTheDocument();
    expect(screen.getByText(/discount/i)).toBeInTheDocument();
    expect(screen.getByText('(VIP Promo)')).toBeInTheDocument();
    expect(screen.getByText(/service charge/i)).toBeInTheDocument();
    expect(screen.getByText(/tip/i)).toBeInTheDocument();
    expect(screen.getAllByText(/tax/i).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/total/i).length).toBeGreaterThan(0);
    expect(screen.getByText(/tendered/i)).toBeInTheDocument();
    expect(screen.getByText(/change/i)).toBeInTheDocument();
  });
});

// ── SALES-HISTORY-EXPORT-NAME-UTC-01 ─────────────────────────────────────────
// The export filename used to be `new Date().toISOString().split('T')[0]` — the UTC
// day. For a +07:00 store the file therefore lands dated YESTERDAY until the operator's
// local clock passes the offset, so a shift exported at 00:30 files itself under the day
// before the shift ended. Every other day-shaped value on the report surfaces already
// comes from the store calendar (REP-03); the filename was the last UTC reading.
const mockStoreTz = vi.hoisted(() => ({ tz: '+07:00' as string | null }));
vi.mock('@/hooks/useStoreTimezone', () => ({
  useStoreTimezone: () => mockStoreTz.tz,
}));

describe('sales history export filename names the store day', () => {
  it('names the file for the store calendar, not the UTC one', async () => {
    // 2026-07-07T17:30Z is 2026-07-08 00:30 in the store's +07:00 zone: the two
    // calendars disagree, which is exactly the window the old code got wrong.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-07-07T17:30:00Z'));
    try {
      mockListSalesScoped.mockResolvedValue({ sales: [sampleSales[0]!], salesHistoryCapped: false });
      mockGetSaleLineMargins.mockResolvedValue([]);
      vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:fake');
      vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
      const downloads: string[] = [];
      vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
        downloads.push(this.download);
      });

      renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
      await waitFor(() => expect(screen.getByText('Export CSV')).toBeInTheDocument());
      fireEvent.click(screen.getByRole('button', { name: 'Export CSV' }));
      await waitFor(() => expect(downloads.length).toBeGreaterThan(0));

      expect(downloads).toContain('sales-export-2026-07-08.csv');
      expect(downloads).not.toContain('sales-export-2026-07-07.csv');
    } finally {
      vi.useRealTimers();
      mockStoreTz.tz = '+07:00';
      vi.restoreAllMocks();
    }
  });
});


// Rounds 53/63/75 pinned the store calendar on the due-soon window, the export
// filename and the pole display. The date RANGE filter was left on instants: the
// `from` bound was `new Date('YYYY-MM-DD')`, which JS parses as UTC midnight, while
// the `to` bound was that same instant pushed to the LOCAL end of day. In a +07:00
// store the lower bound therefore sat at 07:00 local, and every sale rung between
// the store's midnight and 07:00 fell outside a range that named its own day.
describe('sales history date range follows the store calendar', () => {
  it('includes a sale rung before the UTC day started but on the store day', async () => {
    mockStoreTz.tz = '+07:00';
    const earlyMorning = {
      ...sampleSales[0]!,
      id: 'sale-early-0000-bbbb-cccc-ddddeeee',
      // 2026-07-07T19:00Z is 2026-07-08 02:00 in a +07:00 store.
      createdAt: '2026-07-07T19:00:00.000Z',
    };
    const afternoon = {
      ...sampleSales[0]!,
      id: 'sale-afternoon-000-bbbb-cccc-ddddeeee',
      createdAt: '2026-07-08T10:00:00.000Z',
    };
    const nextMorning = {
      ...sampleSales[0]!,
      id: 'sale-nextmorning-00-bbbb-cccc-ddddeeee',
      // 2026-07-08T23:30Z is 2026-07-09 06:30 in the store: a DIFFERENT day.
      createdAt: '2026-07-08T23:30:00.000Z',
    };
    mockListSalesScoped.mockResolvedValue({
      sales: [earlyMorning, afternoon, nextMorning],
      salesHistoryCapped: false,
    });

    const { container } = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(container.querySelectorAll('tbody tr').length).toBe(3));

    const dates = Array.from(
      container.querySelectorAll('input.sales-history-filter-date'),
    ) as HTMLInputElement[];
    const from = dates[0];
    const to = dates[1];
    if (!from || !to) throw new Error('the date range inputs were not rendered');
    fireEvent.change(from, { target: { value: '2026-07-08' } });
    fireEvent.change(to, { target: { value: '2026-07-08' } });

    // Both of the store's 2026-07-08 rows stay; the 07-09 one leaves.
    await waitFor(() => expect(container.querySelectorAll('tbody tr').length).toBe(2));
    // The rows are identified by the receipt cell: displayCode, else the first 8 id chars.
    expect(screen.getByText(/sale-ear/)).toBeInTheDocument();
    expect(screen.getByText(/sale-aft/)).toBeInTheDocument();
    expect(screen.queryByText(/sale-nex/)).toBeNull();
  });
});


// ── The ceiling the screen asks the bridge for ────────────────────────
//
// `SALES_FETCH_LIMIT` is 500 and the bridge returns the NEWEST 500 rows inside the
// tier's window (ORDER BY created_at DESC, id DESC LIMIT). The screen filters, sorts,
// paginates AND exports that array, so with more than 500 sales in the window the count
// line, the filters and the CSV all describe a truncated set while reading as complete.
// A merchant looking for last quarter's receipt finds nothing, and an accountant's
// "all sales in range" export is short — with no hint on screen or in the file.
describe('SalesHistoryScreen — the fetch ceiling is disclosed', () => {
  const atCeiling = (n: number) => Array.from({ length: n }, (_, i) => ({
    id: 'sale-' + String(i).padStart(3, '0') + '-aaaa-bbbb-cccc-ddddeeee',
    status: 'completed',
    createdAt: '2026-07-07T10:00:00.000Z',
    total: { minor_units: 50000, currency: 'IDR' },
    lineCount: 2,
    paymentMethod: 'cash',
    userId: 'user-1',
  }));

  it('says so when the list may be cut off at the ceiling', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: atCeiling(500), salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    expect(await screen.findByTestId('sales-history-truncated')).toBeInTheDocument();
  });

  it('stays quiet below the ceiling, where the list IS the whole window', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: atCeiling(499), salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getByText('Sales History')).toBeInTheDocument());
    expect(screen.queryByTestId('sales-history-truncated')).toBeNull();
  });
});

// ── Sorting, paging, filtering, keyboard rows and the detail cache ──
//
// The cases above pin what the list SAYS. These pin what it does to the
// array behind it: every column header, the page controls, both filters,
// the keyboard path into a row, and the cached second open. None of the
// comparators, the page slice or the filter predicates had ever run.
describe('SalesHistoryScreen — sorting, paging, filters and the detail cache', () => {
  /** A sale fixture factory; ids sort in creation order. */
  function manySales(n: number) {
    return Array.from({ length: n }, (_, i) => ({
      id: 'sale-' + String(i).padStart(3, '0') + '-aaaa-bbbb-cccc-ddddeeee',
      status: 'completed',
      createdAt: '2026-07-07T10:' + String(i % 60).padStart(2, '0') + ':00.000Z',
      total: { minor_units: 1000 * (i + 1), currency: 'IDR' },
      lineCount: (i % 3) + 1,
      paymentMethod: i % 2 === 0 ? 'cash' : 'card',
      userId: 'user-1',
    }));
  }

  /** The aria-sort the header cell reports for a given column label. */
  function ariaSort(label: string): string | null {
    const btn = screen.getByRole('button', { name: label });
    return btn.closest('th')!.getAttribute('aria-sort');
  }

  // The suite's auth mock is module-level mutable; every case here starts
  // from the role fallback rather than whatever the previous case set. The
  // staff and margin reads get the outer suite's defaults because this
  // describe sits outside that beforeEach: an unset listStaffScoped leaves
  // `staff` undefined and the filter toolbar throws on `staff.map`.
  beforeEach(() => {
    mockPermissions.current = undefined;
    mockListStaff.mockResolvedValue(sampleStaff);
    mockGetSaleLineMargins.mockResolvedValue([]);
  });

  it('cycles every sortable column through ascending and descending', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getAllByText('View').length).toBeGreaterThan(0));

    // The list opens on Date, newest first.
    expect(ariaSort('Date')).toBe('descending');
    expect(ariaSort('Receipt')).toBe('none');

    // A DIFFERENT column starts ascending, and its arrow lands on that cell.
    fireEvent.click(screen.getByRole('button', { name: 'Total' }));
    expect(ariaSort('Total')).toBe('ascending');
    expect(ariaSort('Date')).toBe('none');
    // 10000 < 25000 < 50000: the smallest total leads.
    expect(document.querySelector('.sales-history-row-wrap')!.textContent).toContain('sale-003');

    // The same column again flips to descending.
    fireEvent.click(screen.getByRole('button', { name: 'Total' }));
    expect(ariaSort('Total')).toBe('descending');
    expect(document.querySelector('.sales-history-row-wrap')!.textContent).toContain('sale-001');

    // Date returns to its own column. It opens DESCENDING even on a fresh
    // pick, because newest-first is that column's default direction
    // (toggleSort: setSortAsc(key === 'createdAt' ? false : true)); the
    // second click is what turns it ascending.
    fireEvent.click(screen.getByRole('button', { name: 'Date' }));
    expect(ariaSort('Date')).toBe('descending');
    fireEvent.click(screen.getByRole('button', { name: 'Date' }));
    expect(ariaSort('Date')).toBe('ascending');

    // The remaining comparators: receipt, item count, status, payment.
    for (const label of ['Receipt', 'Items', 'Status', 'Payment']) {
      fireEvent.click(screen.getByRole('button', { name: label }));
      expect(ariaSort(label), label).toBe('ascending');
    }
    // A null payment method sorts as an empty string, not as a crash.
    fireEvent.click(screen.getByRole('button', { name: 'Payment' }));
    expect(ariaSort('Payment')).toBe('descending');
  });

  it('pages through the list, then re-slices when the page size changes', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: manySales(30), salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);

    await waitFor(() => expect(screen.getAllByText('Page 1 of 2')[0]!).toBeInTheDocument());
    expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(25);
    expect(screen.getByRole('button', { name: /prev/i })).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => expect(screen.getAllByText('Page 2 of 2')[0]!).toBeInTheDocument());
    expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(5);
    expect(screen.getByRole('button', { name: /next/i })).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: /prev/i }));
    await waitFor(() => expect(screen.getAllByText('Page 1 of 2')[0]!).toBeInTheDocument());

    // A smaller page size re-slices from page 1, not from where the user was.
    fireEvent.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => expect(screen.getAllByText('Page 2 of 2')[0]!).toBeInTheDocument());
    fireEvent.change(screen.getByLabelText(/results per page/i), { target: { value: '10' } });
    await waitFor(() => expect(screen.getAllByText('Page 1 of 3')[0]!).toBeInTheDocument());
    expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(10);
  });

  it('filters by cashier and by date range', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(3));

    // user-2 (Bob) owns exactly one of the three fixtures.
    fireEvent.change(screen.getByLabelText(/filter by cashier/i), { target: { value: 'user-2' } });
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(1));
    expect(document.querySelector('.sales-history-row-wrap')!.textContent).toContain('sale-002');

    fireEvent.change(screen.getByLabelText(/filter by cashier/i), { target: { value: '' } });
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(3));

    // sale-003 was rung on the 6th; a From of the 7th drops it.
    fireEvent.change(document.querySelector('#sh-date-from')!, { target: { value: '2026-07-07' } });
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(2));
    expect(document.body.textContent).not.toContain('sale-003');

    // And a To of the 6th keeps only it.
    fireEvent.change(document.querySelector('#sh-date-from')!, { target: { value: '' } });
    fireEvent.change(document.querySelector('#sh-date-to')!, { target: { value: '2026-07-06' } });
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(1));
    expect(document.querySelector('.sales-history-row-wrap')!.textContent).toContain('sale-003');
  });

  it('opens the detail from the keyboard, but never from a control inside the row', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(3));

    const row = document.querySelector('.sales-history-row-wrap') as HTMLElement;
    // Enter on the focusable row is the keyboard equivalent of the tap.
    fireEvent.keyDown(row, { key: 'Enter' });
    await waitFor(() => expect(screen.getByText('Sale Detail')).toBeInTheDocument());
    expect(mockGetSaleScoped).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(document.body, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByText('Sale Detail')).toBeNull());

    // Space works too (the row is a button-like surface). The sale is served
    // from the detail cache now, so the asserted effect is the PANEL, not a
    // second read.
    fireEvent.keyDown(row, { key: ' ' });
    await waitFor(() => expect(screen.getByText('Sale Detail')).toBeInTheDocument());
    expect(mockGetSaleScoped).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(document.body, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByText('Sale Detail')).toBeNull());

    // A keypress that originates on the View button must NOT bubble into a
    // second open — the row guard exists so the control keeps its own semantics.
    const view = screen.getAllByText('View')[0]!.closest('button')!;
    fireEvent.keyDown(view, { key: 'Enter' });
    expect(screen.queryByText('Sale Detail')).toBeNull();
    // Any other key on the row is inert.
    fireEvent.keyDown(row, { key: 'a' });
    expect(screen.queryByText('Sale Detail')).toBeNull();
  });

  it('re-opens a sale from the cache but still refreshes refunds and margins', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(3));

    fireEvent.click(screen.getAllByText('View')[0]!);
    await waitFor(() => expect(screen.getByText('Sale Detail')).toBeInTheDocument());
    expect(mockGetSaleScoped).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(document.body, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByText('Sale Detail')).toBeNull());

    fireEvent.click(screen.getAllByText('View')[0]!);
    await waitFor(() => expect(screen.getByText('Sale Detail')).toBeInTheDocument());
    // Cached: the sale read is not repeated...
    expect(mockGetSaleScoped).toHaveBeenCalledTimes(1);
    // ...but the two live reads are, because a refund can land between views.
    expect(mockListRefunds).toHaveBeenCalledTimes(2);
    expect(mockGetSaleLineMargins).toHaveBeenCalledTimes(2);
  });

  it('reloads the list after a refund completes', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockGetSaleScoped.mockResolvedValue(sampleDetail);
    mockListRefunds.mockResolvedValue([]);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(3));

    fireEvent.click(screen.getAllByText('View')[0]!);
    await waitFor(() => expect(screen.getByText('Sale Detail')).toBeInTheDocument());
    fireEvent.click(screen.getByText('Refund'));
    await waitFor(() => expect(screen.getByRole('dialog', { name: 'refund-modal' })).toBeInTheDocument());
    const loadsBefore = mockListSalesScoped.mock.calls.length;
    const refundsBefore = mockListRefunds.mock.calls.length;

    fireEvent.click(screen.getByText('Complete Refund'));

    // The refund invalidates the cached detail, re-reads the refund list,
    // then reloads the table so the refunded badge is current.
    await waitFor(() => expect(mockListSalesScoped.mock.calls.length).toBe(loadsBefore + 1));
    expect(mockListRefunds.mock.calls.length).toBe(refundsBefore + 1);
    expect(screen.queryByRole('dialog', { name: 'refund-modal' })).toBeNull();
  });

  it('reveals the Void action on a left swipe and hides it on a right swipe', async () => {
    //
    // sales:void is granted here so the row offers the action; the swipe is
    // the touch path to it (useSwipe needs >50 px within 300 ms).
    mockPermissions.current = ['sales:void'];
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(document.querySelectorAll('.sales-history-row-wrap')).toHaveLength(3));

    const row = document.querySelector('.sales-history-row-wrap') as HTMLElement;
    expect(row.getAttribute('data-revealed')).toBeNull();

    fireEvent.touchStart(row, { touches: [{ clientX: 200, clientY: 10 }] });
    fireEvent.touchEnd(row, { changedTouches: [{ clientX: 100, clientY: 12 }] });
    await waitFor(() => expect(row.getAttribute('data-revealed')).toBe('true'));
    expect(screen.getAllByRole('button', { name: /^Void order / }).length).toBeGreaterThan(0);

    fireEvent.touchStart(row, { touches: [{ clientX: 100, clientY: 10 }] });
    fireEvent.touchEnd(row, { changedTouches: [{ clientX: 200, clientY: 12 }] });
    await waitFor(() => expect(row.getAttribute('data-revealed')).toBeNull());
    mockPermissions.current = undefined;
  });
});


// ── The invoice actions' refusal arms, driven behaviourally ─────────────
// salesHistoryInvoiceTokenGuard.test.ts asserts the SHAPE of these guards by
// reading the source; nothing ran them. With a mutable token the branches are
// reachable: the screen's handlers are useCallback closures that re-read
// sessionToken on every render, so a state change after the token is dropped
// (typing into the NSFP field, or switching the status chip) is enough to arm
// the refusal.
describe('SalesHistoryScreen invoice refusals (round 172)', () => {
  beforeEach(() => {
    wsToken.current = 'session-1';
    // Earlier cases in this file drive the STAFF preset and leave the shared
    // permission mutables there; the e-Faktur actions need the manager grant.
    mockIsManager.current = true;
    mockPermissions.current = undefined;
  });
  afterEach(() => {
    wsToken.current = 'session-1';
    mockIsManager.current = true;
    mockPermissions.current = undefined;
  });

  const openDetail = async (user: ReturnType<typeof userEvent.setup>, detail: SaleDetail) => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockListStaff.mockResolvedValue(sampleStaff);
    mockGetSaleLineMargins.mockResolvedValue([]);
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleScoped.mockResolvedValue(detail);
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getAllByText('View').length).toBeGreaterThan(0));
    await user.click(screen.getAllByText('View')[0]!);
    await screen.findByRole('button', { name: /input e-faktur nsfp|create faktur pengganti/i });
  };

  it('tells the operator the session is gone instead of swallowing a stamp', async () => {
    const user = userEvent.setup();
    await openDetail(user, sampleDetail);
    await user.click(screen.getByRole('button', { name: /input e-faktur nsfp/i }));

    wsToken.current = null;
    // Typing re-renders the screen, so the confirm handler is rebuilt against the
    // null token — the same closure the operator would reach after a session expiry.
    await user.type(document.querySelector('#stamp-nsfp') as HTMLInputElement, '2600000000123');
    await user.click(screen.getByRole('button', { name: /stamp e-faktur/i }));

    expect(await screen.findByText('Please sign in again to continue')).toBeInTheDocument();
    expect(mockStampFakturPajakScoped).not.toHaveBeenCalled();
  });

  const stampedDetail: SaleDetail = {
    ...sampleDetail,
    fakturPajak: { nsfp: '2600000000123', kodeTransaksi: '01', status: '00', formatted: '01002600000000123' },
  };

  it('tells the operator the session is gone instead of swallowing a pengganti', async () => {
    const user = userEvent.setup();
    await openDetail(user, stampedDetail);

    wsToken.current = null;
    // The status chip is a pure client-side filter, so switching it re-renders without
    // touching the list read — the cheapest way to rebuild the handler closures.
    await user.click(screen.getByRole('radio', { name: /voided/i }));
    await user.click(screen.getByRole('button', { name: /create faktur pengganti/i }));

    expect(await screen.findByText('Please sign in again to continue')).toBeInTheDocument();
    expect(mockCreateFakturPenggantiScoped).not.toHaveBeenCalled();
  });

  it('tells the operator the session is gone instead of swallowing a statutory invoice', async () => {
    const user = userEvent.setup();
    await openDetail(user, sampleDetail);

    wsToken.current = null;
    await user.click(screen.getByRole('radio', { name: /voided/i }));
    await user.click(screen.getByRole('button', { name: /issue tax invoice/i }));

    expect(await screen.findByText('Please sign in again to continue')).toBeInTheDocument();
    expect(mockIssueTaxInvoiceScoped).not.toHaveBeenCalled();
  });
});

// ── The two detail generation counters (round 207) ────────────────────
//
// After round 196 these were the last REACHABLE dark statements in the screen:
// `if (gen !== detailGenRef.current) return;` at :619 (the cached re-open) and :663
// (the uncached open). The other dark lines there are guards whose buttons only
// render WITH a detail, or a switch `default` over a closed union — dead by
// construction. These two are not: they exist for a real till gesture. The operator
// taps sale A, the read is slow, and they tap sale B. A's late answer (or A's
// refunds and margins) must not land on B's drawer.
describe('SalesHistoryScreen detail generation guards (round 207)', () => {
  beforeEach(() => {
    wsToken.current = 'session-1';
    mockIsManager.current = true;
    mockPermissions.current = undefined;
    mockListStaff.mockResolvedValue(sampleStaff);
    mockGetSaleLineMargins.mockResolvedValue([]);
  });
  afterEach(() => {
    wsToken.current = 'session-1';
    mockIsManager.current = true;
    mockPermissions.current = undefined;
  });

  /** The sale the operator opens SECOND — a different line so the drawer is tellable. */
  const detailB: SaleDetail = {
    ...sampleDetail,
    id: 'sale-002-aaaa-bbbb-cccc-ddddefff',
    lines: [
      {
        ...sampleDetail.lines[0]!,
        id: 'line-b',
        sale_id: 'sale-002-aaaa-bbbb-cccc-ddddefff',
        sku: 'SKU-002',
      },
    ],
  };

  it('drops the sale read that lands after the operator opened a different sale', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockListRefunds.mockResolvedValue([]);

    let releaseFirst: (v: SaleDetail) => void = () => {};
    const heldRead = new Promise<SaleDetail>((resolve) => {
      releaseFirst = resolve;
    });
    mockGetSaleScoped
      .mockImplementationOnce(() => heldRead)
      .mockImplementationOnce(() => Promise.resolve(detailB));

    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getAllByText('View').length).toBe(3));

    // Sale A: the read never answers yet.
    await user.click(screen.getAllByText('View')[0]!);
    // Sale B, opened while A is still in flight.
    await user.click(screen.getAllByText('View')[1]!);
    expect(await screen.findByText('SKU-002')).toBeInTheDocument();

    // A's trio finally resolves — after B owns the drawer.
    await act(async () => {
      releaseFirst(sampleDetail);
      await heldRead;
    });

    await waitFor(() => expect(screen.getByText('SKU-002')).toBeInTheDocument());
    expect(screen.queryByText('SKU-001')).toBeNull();
  });

  it('does not paint the cached sale refunds onto the sale opened after it', async () => {
    const user = userEvent.setup();
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });

    const staleRefund = {
      id: 'refund-a',
      sale_id: sampleDetail.id,
      total: { minor_units: 12000, currency: 'IDR' },
      reason: 'Stale refund A',
      note: '',
      processed_by: 'user-1',
      created_at: '2026-07-07T12:00:00.000Z',
      lines: [],
    };
    let releaseRefunds: (v: unknown[]) => void = () => {};
    const heldRefunds = new Promise<unknown[]>((resolve) => {
      releaseRefunds = resolve;
    });
    mockListRefunds
      // 1. the first (uncached) open of sale A
      .mockResolvedValueOnce([])
      // 2. the cached re-open of sale A — held open
      .mockImplementationOnce(() => heldRefunds)
      // 3. the open of sale B
      .mockResolvedValue([]);

    // The cached re-open must not read the sale again either: this queue is exactly
    // two reads, so a cache miss would hand B's detail to A.
    mockGetSaleScoped.mockResolvedValueOnce(sampleDetail).mockResolvedValue(detailB);

    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getAllByText('View').length).toBe(3));

    await user.click(screen.getAllByText('View')[0]!);
    await screen.findByText('SKU-001');

    // Re-open sale A: this is the CACHED branch (:615-624), where the refunds read is
    // the only await before the generation check.
    await user.click(screen.getAllByText('View')[0]!);
    // While those refunds are in flight, the operator opens sale B.
    await user.click(screen.getAllByText('View')[1]!);
    expect(await screen.findByText('SKU-002')).toBeInTheDocument();

    await act(async () => {
      releaseRefunds([staleRefund]);
      await heldRefunds;
    });

    await waitFor(() => expect(screen.getByText('SKU-002')).toBeInTheDocument());
    expect(screen.queryByText('Stale refund A')).toBeNull();
    // The cached arm returned BEFORE the margin refresh: margins were read for the
    // first open of A and for B — never for the stale cached re-open.
    expect(mockGetSaleLineMargins).toHaveBeenCalledTimes(2);
  });
});

// ── Sparse detail rows (round 238) ──────────────────────────────────
// The detail fixture every case above shares (sampleDetail) supplies EVERY
// optional field of the sale and of its lines, so the ?? fallbacks in the
// detail dialog -- subtotal, taxTotal, serviceCharge, tip, tendered, unit price,
// line total, margin percent, modifier choice -- never ran their right arm.
// These cases render the shapes the backend can legally produce.
describe('SalesHistoryScreen — a detail with optional fields absent (round 238)', () => {
  beforeEach(() => {
    mockListStaff.mockResolvedValue(sampleStaff);
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    mockListRefunds.mockResolvedValue([]);
    mockGetSaleLineMargins.mockResolvedValue([]);
  });

  async function openFirstSale() {
    const user = userEvent.setup();
    const view = renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getAllByText('View').length).toBeGreaterThan(0));
    await user.click(screen.getAllByText('View')[0]!);
    await waitFor(() => expect(screen.getByText('Sale Detail')).toBeInTheDocument());
    return { user, view };
  }

  it('falls back to the total, hides empty money rows and prints an unpriced line', async () => {
    const saleId = sampleSales[0]!.id;
    const sparse = {
      id: saleId, status: 'completed', createdAt: '2026-07-07T10:00:00.000Z',
      total: { minor_units: 50000, currency: 'IDR' },
      lineCount: 2, paymentMethod: 'cash', userId: 'user-1',
      // Absent: subtotal, taxTotal, serviceChargeMinor, tipMinor, discountPercent,
      // discountLabel, tenderedMinor, fakturPajak, statutoryNumber.
      displayCode: 'R-9', taxEstimateNote: null, refundedQtyByLine: {},
      lines: [
        {
          id: 'line-1', sale_id: saleId, sku: 'SKU-1', qty: 2,
          unit_price: null, line_total: null, line_position: 1,
          // A line that carries tax while the sale total carries none: the Tax
          // column is per LINE, so its header must still appear.
          tax_amount: { minor_units: 1100, currency: 'IDR' }, tax_rate_id: null,
          tax_breakdown_json: null, serial_number: null, course: null,
          // A modifier with no choice -- the pill prints its name.
          modifiers_json: JSON.stringify([{ name: 'Extra shot' }]),
        },
        {
          id: 'line-2', sale_id: saleId, sku: 'SKU-2', qty: 1,
          unit_price: { minor_units: 1000, currency: 'IDR' },
          line_total: null, line_position: 2,
          tax_amount: { minor_units: 0, currency: 'IDR' }, tax_rate_id: null,
          tax_breakdown_json: null, serial_number: null, course: null,
          modifiers_json: '[]',
        },
      ],
    } as unknown as SaleDetail;
    mockGetSaleScoped.mockResolvedValue(sparse);
    const { view } = await openFirstSale();
    const inDialog = within(screen.getByRole('dialog'));

    // No subtotal -> the TOTAL stands in for it (not a blank, not NaN).
    expect(inDialog.getAllByText(/subtotal/i).length).toBeGreaterThan(0);
    // No taxTotal / serviceCharge / tip / tendered -> those rows do not exist.
    expect(inDialog.queryByText(/service charge/i)).toBeNull();
    expect(inDialog.queryByText(/^tip/i)).toBeNull();
    expect(inDialog.queryByText(/tendered/i)).toBeNull();
    // A per-line tax column exists because line-1 carries tax.
    expect(inDialog.getByText(/^tax/i)).toBeInTheDocument();
    // The unpriced line prints an em dash where its unit price would be, and the
    // modifier pill falls back to the modifier name.
    expect(inDialog.getByText('Extra shot')).toBeInTheDocument();
    expect(inDialog.getAllByText('—').length).toBeGreaterThan(0);
    view.unmount();
  });

  it('shows the discount percentage when the sale carries no discount label', async () => {
    mockGetSaleScoped.mockResolvedValue({
      ...sampleDetail,
      subtotal: { minor_units: 100000, currency: 'IDR' },
      total: { minor_units: 70000, currency: 'IDR' },
      taxTotal: null,
      discountLabel: null,
      discountPercent: 30,
      tenderedMinor: 0,
    } as unknown as SaleDetail);
    const { view } = await openFirstSale();
    const inDialog = within(screen.getByRole('dialog'));

    expect(inDialog.getByText('(30%)')).toBeInTheDocument();
    // tenderedMinor 0 is a sale with no tender recorded, not a cash sale.
    expect(inDialog.queryByText(/tendered/i)).toBeNull();
    view.unmount();
  });

  it('fills all three margin cells for a line the margin read skipped', async () => {
    const twoLines = {
      ...sampleDetail,
      lines: [
        sampleDetail.lines[0],
        {
          ...sampleDetail.lines[0]!,
          id: 'line-2', sku: 'SKU-2', qty: 1,
          // No price snapshot on the line: the margin columns then format in the
          // SALE's currency rather than the line's.
          unit_price: null,
          line_total: null,
        },
      ],
    } as unknown as SaleDetail;
    mockGetSaleScoped.mockResolvedValue(twoLines);
    // The margin report names ONE of the two lines: the other must still fill
    // Cost, Margin and Margin % so the row keeps the header width.
    mockGetSaleLineMargins.mockResolvedValue([
      { sale_line_id: 'line-2', unit_cost_minor: 800, margin_minor: 200, currency: 'IDR', margin_percent: null },
    ]);
    const { view } = await openFirstSale();
    await waitFor(() => expect(within(screen.getByRole('dialog')).getAllByText('Cost').length).toBeGreaterThan(0));
    const inDialog = within(screen.getByRole('dialog'));

    // Line-1 is absent from the read: three em dashes.
    expect(inDialog.getAllByText('—').length).toBeGreaterThanOrEqual(3);
    // Line-2 has a margin row with no percentage: prints 0.0%, not NaN%.
    expect(inDialog.getByText('0.0%')).toBeInTheDocument();
    view.unmount();
  });
});

// ── Two columns the fixtures never produced ──
describe('SalesHistoryScreen — the cashier id in the search, and a sale with a display code (round 242)', () => {
  beforeEach(() => {
    mockPermissions.current = undefined;
    mockListStaff.mockResolvedValue(sampleStaff);
    mockGetSaleLineMargins.mockResolvedValue([]);
  });

  // The text search matches the CASHIER's id as well as the receipt code, the faktur
  // number, the payment method and the raw id. Every search case in the suite typed a
  // receipt fragment or a payment word, so this arm had never matched anything.
  it('finds a sale by the cashier id typed into the search box', async () => {
    mockListSalesScoped.mockResolvedValue({ sales: sampleSales, salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getAllByText('View')).toHaveLength(3));

    const search = screen.getAllByRole('textbox')[0]!;
    fireEvent.change(search, { target: { value: 'user-2' } });
    await waitFor(() => expect(screen.getAllByText('View')).toHaveLength(1));
    // user-2 owns sale-002 only, and 'user-2' appears nowhere else in the list.
    expect(document.querySelector('.sales-history-row-wrap')!.textContent).toContain('Bob');
  });

  // A sale WITH a display code prints the code and then its raw id beneath it; every
  // fixture in the suite carries no displayCode, so the sub-line had never rendered.
  it('prints the receipt code above its raw id when the sale has a display code', async () => {
    mockListSalesScoped.mockResolvedValue({
      sales: [{ ...sampleSales[0]!, displayCode: 'TRX-0013' }],
      salesHistoryCapped: false,
    });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getByText('TRX-0013')).toBeInTheDocument());
    expect(screen.getByText(/ID: sale-001/)).toBeInTheDocument();
  });

  // A sale that records no cashier at all. The search must read its missing user id as
  // an empty string rather than throwing on it -- every fixture in the suite carried one.
  it('searches a sale that records no cashier without throwing', async () => {
    const { userId: _omitted, ...noCashier } = sampleSales[0]!;
    mockListSalesScoped.mockResolvedValue({ sales: [noCashier], salesHistoryCapped: false });
    renderWithProvidersSync(<SalesHistoryScreen />, salesFtl, sharedFtl);
    await waitFor(() => expect(screen.getAllByText('View')).toHaveLength(1));

    fireEvent.change(screen.getAllByRole('textbox')[0]!, { target: { value: 'cash' } });
    // The payment method still matches, so the row survives; the user-id read is skipped.
    await waitFor(() => expect(screen.getAllByText('View')).toHaveLength(1));
    fireEvent.change(screen.getAllByRole('textbox')[0]!, { target: { value: 'alice' } });
    await waitFor(() => expect(screen.queryAllByText('View')).toHaveLength(0));
  });
});
