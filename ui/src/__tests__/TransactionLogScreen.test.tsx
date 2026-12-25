// ── TransactionLogScreen — unit tests ───────────────────────────────
//
// New component baseline coverage.
// Covers: loading state, empty state, renders transactions, filters,
// row expand/collapse, no-session guard.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { ToastProvider } from '@/components/Toast';
import userEvent from '@testing-library/user-event';
import TransactionLogScreen from '@/features/inventory/TransactionLogScreen';
import type { InventoryTransaction, InventoryLocation, InventoryTransactionLine } from '@/api/inventory';

// ── Hoisted mocks ──────────────────────────────────────────────────

const { mockListTransactions, mockListLocations, mockGetTransaction } = vi.hoisted(() => ({
  mockListTransactions: vi.fn<(...args: unknown[]) => unknown>(),
  mockListLocations: vi.fn<(...args: unknown[]) => unknown>(),
  mockGetTransaction: vi.fn<(...args: unknown[]) => unknown>(),
}));

vi.mock('@/api/inventory', () => ({
  listInventoryTransactions: mockListTransactions,
  listInventoryLocations: mockListLocations,
  getInventoryTransaction: mockGetTransaction,
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    sessionToken: 'mock-token',
  }),
}));

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({
    l10n: { bundles: [], getString: (id: string) => id },
  }),
  Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
}));

// ── Test data factories ────────────────────────────────────────────

function tx(overrides: Partial<InventoryTransaction> = {}): InventoryTransaction {
  return {
    id: `tx-${Math.random().toString(36).slice(2, 6)}`,
    location_id: 'loc-main',
    staff_id: 'user-1',
    type: 'sale',
    notes: null,
    created_at: new Date().toISOString(),
    ...overrides,
  } as InventoryTransaction;
}

function loc(overrides: Partial<InventoryLocation> = {}): InventoryLocation {
  return {
    id: 'loc-main',
    name: 'Main Store',
    ...overrides,
  } as InventoryLocation;
}

function line(overrides: Partial<InventoryTransactionLine> = {}): InventoryTransactionLine {
  return {
    id: 'line-1',
    transaction_id: 'tx-1',
    sku: 'SKU-001',
    product_name: 'Widget',
    qty: 5,
    barcode_scanned: null,
    ...overrides,
  } as InventoryTransactionLine;
}

// ── Default mocks ──────────────────────────────────────────────────

function mockDefaultSuccess() {
  mockListTransactions.mockResolvedValue([
    tx({ id: 'tx-1', type: 'sale', created_at: '2026-07-19T10:00:00.000Z' }),
    tx({ id: 'tx-2', type: 'transfer', location_id: 'loc-wh', created_at: '2026-07-19T11:00:00.000Z' }),
  ]);
  mockListLocations.mockResolvedValue([
    loc({ id: 'loc-main', name: 'Main Store' }),
    loc({ id: 'loc-wh', name: 'Warehouse A' }),
  ]);
  mockGetTransaction.mockResolvedValue([
    {} as InventoryTransaction,
    [line()],
  ]);
}

// ── Render helper ──────────────────────────────────────────────────

async function renderPage() {
  return renderInAct(<ToastProvider><TransactionLogScreen /></ToastProvider>);
}

// ── Tests ──────────────────────────────────────────────────────────

describe('TransactionLogScreen', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  // ── Page heading ────────────────────────────────────────────────

  // WHY A DOM ASSERTION AND NOT AN AXE RUN: axe's `page-has-heading-one` cannot
  // reach a verdict under jsdom (both a document with an <h1> and one without
  // return `incomplete` / `error-occurred`), measured 2026-10-27. The title was
  // an <h2> while the screen had no <h1>; reverting it left this file green.
  it('exposes the screen title as the page heading', async () => {
    mockListTransactions.mockResolvedValue([]);
    mockListLocations.mockResolvedValue([]);

    const { container } = await renderPage();

    const h1s = Array.from(container.querySelectorAll('h1'));
    expect(h1s, 'the transaction log must carry exactly one level-one heading').toHaveLength(1);
    // @fluent/react is mocked above to a passthrough with getString -> id, so the
    // Localized child falls through as its own text.
    expect(h1s[0]!.textContent?.trim()).toBe('Inventory Transaction Log');
  });

  // ── Loading state ───────────────────────────────────────────────

  it('shows loading indicator initially', async () => {
    // Never-resolving promise to keep loading=true
    mockListTransactions.mockReturnValue(new Promise(() => {}));
    mockListLocations.mockReturnValue(new Promise(() => {}));

    await renderPage();

    expect(screen.getByText('Loading...')).toBeInTheDocument();
  });

  // ── Renders title and table ─────────────────────────────────────

  it('renders the page title', async () => {
    mockDefaultSuccess();
    await renderPage();

    expect(
      screen.getByRole('heading', { name: /Inventory Transaction Log/i }),
    ).toBeInTheDocument();
  });

  it('renders transaction rows when data loads', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    // Check for the badge elements (not the select option text)
    const badges = document.querySelectorAll('.badge');
    expect(badges.length).toBe(2);
    expect(badges[0]!.textContent).toMatch(/sale/i);
    expect(badges[1]!.textContent).toMatch(/transfer/i);
  });

  it('renders filter dropdowns', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.getByLabelText('Location')).toBeInTheDocument();
    });

    expect(screen.getByLabelText('Staff')).toBeInTheDocument();
    expect(screen.getByLabelText('Type')).toBeInTheDocument();
    expect(screen.getByLabelText('Start Date')).toBeInTheDocument();
    expect(screen.getByLabelText('End Date')).toBeInTheDocument();
  });

  // ── Location filter ─────────────────────────────────────────────

  it('populates location filter dropdown from API', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      const select = screen.getByLabelText('Location') as HTMLSelectElement;
      expect(select.options.length).toBeGreaterThanOrEqual(3); // All + 2 locations
    });
  });

  // ── Row expand / collapse ───────────────────────────────────────

  it('expands a row to show details on click', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    // Click the first Details button
    const detailsButtons = screen.getAllByText('Details');
    await userEvent.click(detailsButtons[0]!);

    await waitFor(() => {
      expect(mockGetTransaction).toHaveBeenCalledTimes(1);
    });

    // Expanded lines table should show the product name
    await waitFor(() => {
      expect(screen.getByText('SKU-001')).toBeInTheDocument();
    });
  });

  // The Details BUTTON, as an element, must toggle the row.
  //
  // The two cases above click the TEXT and pass -- but they never click the button.
  // `getAllByText('Details')[0]` resolves to the <span> inside
  // TransactionLogScreen.tsx:273-277, and a userEvent.click on it BUBBLES to the <tr>'s
  // onClick at :256. So the existing suite exercises the ROW control and leaves the
  // BUTTON completely untested -- which is exactly how it came to ship with no onClick at
  // all.
  //
  // Two defects follow from that one missing attribute:
  //   1. a control that renders, reads as actionable, and does nothing;
  //   2. a NESTED interactive -- a <button> inside a row that already carries
  //      role="button" (:250) -- which axe reports as aria-nested-interactive, and which
  //      a screen reader announces as a button inside a button.
  // The rest of the machinery is all present and wired: `expandedTxId` (:33),
  // `handleRowClick` (:70-90), the detail block at :280. Only the button's onClick is
  // absent, so the whole affordance is dead in one attribute.
  it('keeps the Details button actionable on its own, not via the row', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    const detailsBtn = document.querySelector('button.log-detail-btn') as HTMLButtonElement | null;
    expect(detailsBtn, 'the Details button element is not rendered').not.toBeNull();

    // Clicking the button must expand the row EXACTLY once. Before the fix this was 2:
    // the button had no handler and only worked because the click bubbled to the row, so
    // the 'expansion' was the row's, and any real handler added without stopPropagation
    // would double-toggle (open-then-closed = a visible no-op).
    mockGetTransaction.mockClear();
    await userEvent.click(detailsBtn!);
    await waitFor(() => {
      expect(
        mockGetTransaction.mock.calls.length,
        'one click on Details must expand the row exactly once -- the button fires AND ' +
          'the bubble to the row fires, so without stopPropagation it toggles twice',
      ).toBe(1);
    });
    await waitFor(() => {
      expect(screen.getByText('SKU-001')).toBeInTheDocument();
    });
  });
  it('collapses expanded row when clicked again', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    // Expand
    const detailsButtons = screen.getAllByText('Details');
    await userEvent.click(detailsButtons[0]!);
    await waitFor(() => {
      expect(mockGetTransaction).toHaveBeenCalledTimes(1);
    });

    // Collapse by clicking again
    await userEvent.click(detailsButtons[0]!);
    await waitFor(() => {
      // After collapsing, expanded lines should be hidden
      expect(screen.queryByText('Widget')).not.toBeInTheDocument();
    });
  });

  // ── Filter by location ──────────────────────────────────────────

  it('filters transactions by location', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    // Both transactions visible initially
    const rowsBefore = document.querySelectorAll('.log-row-expandable');
    expect(rowsBefore.length).toBe(2);

    // Select location filter — only Main Store has a sale
    const locationSelect = screen.getByLabelText('Location') as HTMLSelectElement;
    await userEvent.selectOptions(locationSelect, 'loc-wh');

    // Only 1 row visible now (the transfer)
    await waitFor(() => {
      const rows = document.querySelectorAll('.log-row-expandable');
      expect(rows.length).toBe(1);
    });
  });

  // ── Durable load error (INV-08) ────────────────────────────────

  it('shows a persistent error with retry when the initial load fails', async () => {
    mockListTransactions.mockRejectedValue(new Error('boom'));
    mockListLocations.mockRejectedValue(new Error('boom'));
    await renderPage();

    await waitFor(() => {
      expect(document.querySelector('.log-error')).toBeInTheDocument();
    });
    expect(document.querySelector('.log-error')!.textContent).toContain('inv-log-error-load');
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  });

  it('recovers when Retry succeeds after a failed initial load', async () => {
    mockListTransactions
      .mockRejectedValueOnce(new Error('boom'))
      .mockResolvedValueOnce([
        tx({ id: 'tx-1', type: 'sale', created_at: '2026-07-19T10:00:00.000Z' }),
      ]);
    mockListLocations
      .mockRejectedValueOnce(new Error('boom'))
      .mockResolvedValueOnce([loc({ id: 'loc-main', name: 'Main Store' })]);
    await renderPage();

    await waitFor(() => {
      expect(document.querySelector('.log-error')).toBeInTheDocument();
    });

    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));

    await waitFor(() => {
      expect(document.querySelector('.log-error')).not.toBeInTheDocument();
    });
    expect(document.querySelectorAll('.log-row-expandable').length).toBe(1);
  });

  // ── Row count with no results ───────────────────────────────────

  it('shows empty table when no transactions match filters', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    // Filter by Staff = 'All' then verify we can still see rows
    const staffSelect = screen.getByLabelText('Staff') as HTMLSelectElement;
    expect(staffSelect.options.length).toBe(2); // "All" + "user-1"

    // Set filter to a date range that excludes all transactions
    const startDate = screen.getByLabelText('Start Date') as HTMLInputElement;
    await userEvent.clear(startDate);
    await userEvent.type(startDate, '2030-01-01');

    await waitFor(() => {
      const rows = document.querySelectorAll('.log-row-expandable');
      expect(rows.length).toBe(0);
    });
  });

  // ── Row keyboard reachability (C24) ─────────────────────────────
  //
  // The row toggles the detail panel, so a mouse-only onClick left it
  // unreachable by keyboard: no tab stop, no announced role, no name.
  // These assertions fail on exactly that shape, which is why they exist
  // rather than relying on the a11y suite -- that suite mounts this screen
  // only to count rows and never asserts the row's semantics.

  it('exposes each row as a named, focusable button with its state', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    const rows = document.querySelectorAll<HTMLTableRowElement>('.log-row-expandable');
    expect(rows.length).toBe(2);

    const first = rows[0]!;
    // Reachable: a keyboard user must be able to land on it.
    expect(first.tabIndex).toBe(0);
    // Announced as a control, in its state.
    expect(first).toHaveAttribute('role', 'button');
    expect(first).toHaveAttribute('aria-expanded', 'false');
    // Named: an unlabelled control announces only "button".
    // (getString is stubbed to return the id.)
    expect(first.getAttribute('aria-label')).toBe('inv-log-row-expand-aria');

    // And it actually takes focus.
    first.focus();
    expect(document.activeElement).toBe(first);
  });

  it('expands and collapses a row from the keyboard alone', async () => {
    mockDefaultSuccess();
    await renderPage();

    await waitFor(() => {
      expect(screen.queryByText('Loading...')).not.toBeInTheDocument();
    });

    const first = document.querySelector<HTMLTableRowElement>('.log-row-expandable')!;
    first.focus();

    // Enter expands -- no mouse involved anywhere in this test.
    await userEvent.keyboard('{Enter}');
    await waitFor(() => {
      expect(mockGetTransaction).toHaveBeenCalledTimes(1);
    });
    expect(document.querySelector('.log-row-expandable')).toHaveAttribute('aria-expanded', 'true');

    // Space collapses it, matching the convention used by the loyalty table.
    await userEvent.keyboard(' ');
    await waitFor(() => {
      expect(document.querySelector('.log-row-expandable')).toHaveAttribute('aria-expanded', 'false');
    });
  });
});


// ── Date range on the store calendar ────────────────────────────────
//
// Rounds 53/63/94 pinned the store calendar on the due-soon window, the export
// filename and the sales-history range. This screen had the same shape and worse
// arithmetic: the start bound was new Date(startDate) -- UTC midnight, i.e. 07:00
// local in a +07:00 store -- and the end bound was that same instant plus one day
// minus a millisecond, which is 06:59:59 local on the day AFTER the one the operator
// picked. The window was therefore shifted seven hours in both directions: it hid
// the first seven hours of the start date and showed the first seven hours of the
// day after the end date.
const mockStoreTz = vi.hoisted(() => ({ tz: '+07:00' as string | null }));
vi.mock('@/hooks/useStoreTimezone', () => ({
  useStoreTimezone: () => mockStoreTz.tz,
}));

describe('TransactionLogScreen date range follows the store calendar', () => {
  it('keeps the store day it named and drops the next one', async () => {
    mockStoreTz.tz = '+07:00';
    const earlyMorning = tx({
      id: 'tx-early',
      staff_id: 'early-staff',
      // 2026-07-07T19:00Z is 2026-07-08 02:00 in a +07:00 store.
      created_at: '2026-07-07T19:00:00.000Z',
    });
    const midday = tx({
      id: 'tx-noon',
      staff_id: 'noon-staff',
      created_at: '2026-07-08T05:00:00.000Z',
    });
    const nextDay = tx({
      id: 'tx-late',
      staff_id: 'late-staff',
      // 2026-07-08T19:30Z is 2026-07-09 02:30 in the store: a DIFFERENT day.
      created_at: '2026-07-08T19:30:00.000Z',
    });
    mockListTransactions.mockResolvedValue([earlyMorning, midday, nextDay]);
    mockListLocations.mockResolvedValue([loc()]);
    mockGetTransaction.mockResolvedValue({ lines: [] });

    const rowText = () =>
      Array.from(document.querySelectorAll('tbody tr'))
        .map((r) => r.textContent ?? '')
        .join(' | ');

    await renderPage();
    await waitFor(() => {
      expect(rowText()).toContain('early-staff');
    });

    fireEvent.change(screen.getByLabelText('Start Date'), { target: { value: '2026-07-08' } });
    fireEvent.change(screen.getByLabelText('End Date'), { target: { value: '2026-07-08' } });

    // The store's 2026-07-08 rows stay, and the row that belongs to 07-09 goes.
    await waitFor(() => {
      expect(rowText()).not.toContain('late-staff');
    });
    expect(rowText()).toContain('early-staff');
    expect(rowText()).toContain('noon-staff');
  });
});


describe('TransactionLogScreen stamps follow the store calendar', () => {
  it('dates a movement by the store day, not the machine running the till', async () => {
    // INVENTORY-STAMPS-DEVICE-ZONE-01: the row cell was `new Date(tx.created_at)
    // .toLocaleString(numLocale)` — the DEVICE zone, even though the screen already
    // held a storeTz (the round-95 date-window repair) and calls formatStoreTimestamp
    // nowhere. A UTC store on this +07:00 host reads the movement one day late.
    mockStoreTz.tz = '+00:00';
    mockListTransactions.mockResolvedValue([
      tx({ id: 'tx-stamp', staff_id: 'stamp-staff', created_at: '2026-07-07T17:30:00.000Z' }),
    ]);
    mockListLocations.mockResolvedValue([loc()]);
    mockGetTransaction.mockResolvedValue({ lines: [] });

    await renderPage();
    await waitFor(() => {
      expect(document.body.textContent).toContain('stamp-staff');
    });

    const row = Array.from(document.querySelectorAll('tbody tr')).find(
      (r) => (r.textContent ?? '').includes('stamp-staff'),
    );
    expect(row?.textContent).not.toContain('7/8/2026');
    expect(row?.textContent).toContain('7/7/2026');
  });
});
