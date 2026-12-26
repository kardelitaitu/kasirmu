/**
 * Table Management — the flows the sibling suite never reaches.
 *
 * `TableManagementScreen.test.tsx` (2,496 lines, 85 cases) exercises the happy
 * paths: open a tab, move it, merge it, reserve, edit and delete a table, add and
 * rename a section. This suite is the other half of the same screen, chosen by
 * measured uncovered lines (76.91% before this file):
 *
 *   · the arrange-mode RESIZE drag — `handlePointerDownResize` /
 *     `handlePointerMoveResize` / `handlePointerUpResize` had never run, so the
 *     clamp, the circle/square square-off and the refused-write restore were all
 *     unproven;
 *   · the SECTION DELETE consent dialog — the destructive write was only ever
 *     reachable through `window.confirm()` in the old code, and after the move to
 *     `ConfirmDialog` neither the confirm nor the cancel half had a test;
 *   · the two "nothing can receive this" branches of Move and Merge, which are the
 *     only place the empty-destination copy is rendered;
 *   · the X / Cancel dismissal of every modal on the screen (five dialogs);
 *   · the Add Table payload as built from the section chip, capacity and shape
 *     controls, plus the two Add Section branches (duplicate name, refused write).
 *
 * The resize cases override `getBoundingClientRect` on `.tables-floorplan`:
 * jsdom reports a zero-size box, and the move handler bails on `rect.width <= 0`,
 * so without the stub a drag is indistinguishable from no drag at all.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor, fireEvent, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import TableManagementScreen from '@/features/tables/TableManagementScreen';
import { ToastProvider } from '@/components/Toast';
import { renderWithWorkspace, MOCK_SESSION_TOKEN } from '@/test-utils';
import tablesFtl from '@/locales/tables.ftl?raw';
import type { Table } from '@/api/tables';
import type * as SalesApi from '@/api/sales';
import { resetMemoryLeasesForTest } from '@/features/sales/hooks/useTabLeases';

const {
  mockListTables,
  mockListSections,
  mockUpdateTableStatus,
  mockReleaseTable,
  mockListOpenBills,
  mockCreateTable,
  mockUpdateTable,
  mockDeleteTable,
  mockGetHeldCart,
  mockHoldCart,
  mockDeleteHeldCart,
  mockPrintSalesReceipt,
  mockGetSetting,
  mockSetSetting,
} = vi.hoisted(() => ({
  mockListTables: vi.fn(),
  mockListSections: vi.fn(),
  mockUpdateTableStatus: vi.fn(),
  mockReleaseTable: vi.fn(),
  mockListOpenBills: vi.fn(),
  mockCreateTable: vi.fn(),
  mockUpdateTable: vi.fn(),
  mockDeleteTable: vi.fn(),
  mockGetHeldCart: vi.fn(),
  mockHoldCart: vi.fn(),
  mockDeleteHeldCart: vi.fn(),
  mockPrintSalesReceipt: vi.fn(),
  mockGetSetting: vi.fn(),
  mockSetSetting: vi.fn(),
}));

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<typeof SalesApi>();
  return {
    ...actual,
    listOpenBillsScoped: (_token: string) => mockListOpenBills(),
    getHeldCartScoped: (_token: string, id: string) => mockGetHeldCart(id),
    holdCartScoped: (_token: string, args: unknown) => mockHoldCart(args),
    deleteHeldCartScoped: (_token: string, id: string) => mockDeleteHeldCart(id),
    printSalesReceipt: (_token: string, args: unknown) => mockPrintSalesReceipt(args),
  };
});

vi.mock('@/api/tables', () => ({
  listTables: (section?: string) => mockListTables(section),
  listTablesScoped: (_token: string, section?: string) => mockListTables(section),
  listSections: () => mockListSections(),
  listSectionsScoped: (_token: string) => mockListSections(),
  updateTableStatus: (userId: string, id: string, status: string) =>
    mockUpdateTableStatus(userId, id, status),
  updateTableStatusScoped: (_token: string, id: string, status: string) =>
    mockUpdateTableStatus(_token, id, status),
  releaseTable: (userId: string, id: string) => mockReleaseTable(userId, id),
  releaseTableScoped: (_token: string, id: string) => mockReleaseTable(_token, id),
  createTable: (_token: string, table: Table) => mockCreateTable(table),
  createTableScoped: (_token: string, table: Table) => mockCreateTable(table),
  updateTable: (_token: string, table: Table) => mockUpdateTable(table),
  updateTableScoped: (_token: string, table: Table) => mockUpdateTable(table),
  deleteTable: (_token: string, id: string) => mockDeleteTable(id),
  deleteTableScoped: (_token: string, id: string) => mockDeleteTable(id),
}));

vi.mock('@/api/settings', () => ({
  getSettingScoped: (...args: unknown[]) => mockGetSetting(...args),
  setSettingScoped: (...args: unknown[]) => mockSetSetting(...args),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({ session: { user_id: 'user-1' } }),
}));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(tablesFtl));
const l10n = new ReactLocalization([bundle]);

function renderScreen() {
  return renderWithWorkspace(
    <LocalizationProvider l10n={l10n}>
      <ToastProvider>
        <TableManagementScreen />
      </ToastProvider>
    </LocalizationProvider>,
  );
}

function makeTable(overrides: Partial<Table> = {}): Table {
  return {
    id: 't-1',
    name: 'Table 1',
    capacity: 4,
    pos_x: 10,
    pos_y: 20,
    shape: 'circle',
    width: 8,
    height: 8,
    status: 'available',
    active_sale_id: null,
    section: 'Main',
    active: true,
    sort_order: 1,
    created_at: '',
    updated_at: '',
    ...overrides,
  };
}

function makeBill(overrides: Record<string, unknown> = {}) {
  return {
    id: 'bill-1',
    label: 'Table 1',
    item_count: 1,
    total_minor: 25000,
    currency: 'IDR',
    created_at: '2026-10-12T00:00:00Z',
    bill_type: 'open_bill',
    customer_name: null,
    ...overrides,
  };
}

/** Open the detail panel for the single mounted table. */
async function openDetail(table: Table) {
  mockListTables.mockResolvedValue([table]);
  renderScreen();
  await waitFor(() => expect(screen.getByText(table.name)).toBeDefined());
  await userEvent.click(screen.getByText(table.name).closest('button')!);
  await waitFor(() => expect(document.querySelector('.tables-detail')).toBeDefined());
}

/**
 * jsdom lays nothing out: every box is 0×0, and `handlePointerMoveResize`
 * refuses to compute a delta from a box with no width. Giving the floorplan a
 * real box is what makes a pointer drag mean anything here.
 */
function stubFloorplanBox(width = 800, height = 600) {
  const floorplan = document.querySelector('.tables-floorplan');
  if (!floorplan) throw new Error('floorplan is not mounted');
  floorplan.getBoundingClientRect = () =>
    ({
      width,
      height,
      left: 0,
      top: 0,
      right: width,
      bottom: height,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    }) as DOMRect;
}

/** The rendered <button> that carries the table's left/top/width/height style. */
function tableButtonFor(handle: HTMLElement): HTMLElement {
  const button = handle.closest('button');
  if (!button) throw new Error('resize handle is not inside the table button');
  return button;
}

/**
 * The detail panel is also `role="dialog"`, so a modal opened from it makes two.
 * Every modal in this screen is rendered last, which is the one an operator sees
 * on top and the one these cases mean.
 */
function topDialog(): HTMLElement {
  const dialogs = screen.getAllByRole('dialog');
  const last = dialogs[dialogs.length - 1];
  if (!last) throw new Error('no dialog is open');
  return last;
}

/** The header ✕ of a modal. Its aria-label comes from the `close` FTL key, which
 *  the tables bundle does not carry, so it is not addressable by a friendly label. */
async function clickModalX(dialog: HTMLElement) {
  const button = dialog.querySelector('.tables-modal-close-btn');
  if (!button) throw new Error('modal has no header close button');
  await userEvent.click(button as HTMLElement);
}

async function enterArrangeWithSelection(table: Table) {
  mockListTables.mockResolvedValue([table]);
  renderScreen();
  await waitFor(() => expect(screen.getByText(table.name)).toBeDefined());
  await userEvent.click(screen.getByTestId('tables-arrange-mode-btn'));
  await userEvent.click(screen.getByText(table.name).closest('button')!);
  const handle = await screen.findByTestId(`tables-resize-handle-${table.name}`);
  stubFloorplanBox();
  return handle;
}

describe('TableManagementScreen — resize, consent and modal dismissal', () => {
  beforeEach(() => {
    resetMemoryLeasesForTest();
    for (const fn of [
      mockListTables,
      mockListSections,
      mockUpdateTableStatus,
      mockReleaseTable,
      mockListOpenBills,
      mockCreateTable,
      mockUpdateTable,
      mockDeleteTable,
      mockGetHeldCart,
      mockHoldCart,
      mockDeleteHeldCart,
      mockPrintSalesReceipt,
      mockGetSetting,
      mockSetSetting,
    ]) {
      fn.mockReset();
    }
    mockListTables.mockResolvedValue([]);
    mockListSections.mockResolvedValue([]);
    mockListOpenBills.mockResolvedValue([]);
    mockHoldCart.mockResolvedValue({ id: 'new-held-id' });
    mockDeleteHeldCart.mockResolvedValue(undefined);
    mockPrintSalesReceipt.mockResolvedValue({ printed: true });
    mockGetSetting.mockResolvedValue(null);
    mockSetSetting.mockResolvedValue(undefined);
    mockUpdateTableStatus.mockImplementation((_token: string, id: string, status: string) =>
      Promise.resolve(makeTable({ id, status })),
    );
    mockReleaseTable.mockImplementation((_token: string, id: string) =>
      Promise.resolve(makeTable({ id, status: 'cleaning' })),
    );
    mockCreateTable.mockImplementation((table: Table) =>
      Promise.resolve(makeTable({ ...table, id: 't-new' })),
    );
    mockUpdateTable.mockImplementation((table: Table) => Promise.resolve(table));
    mockDeleteTable.mockResolvedValue(undefined);
  });

  // ── Arrange-mode resize ────────────────────────────────────────────────

  it('resizes a rectangular table by pointer drag and persists the clamped dimensions', async () => {
    const table = makeTable({ shape: 'rectangle', width: 8, height: 8 });
    const handle = await enterArrangeWithSelection(table);

    fireEvent.pointerDown(handle, { clientX: 100, clientY: 100, pointerId: 1 });
    // 200px of 800 is 25%; 100px of 600 is 16.67%. The handler rounds to even
    // percentages, so 8+25 → 34 and 8+16.67 → 24 (round(12.33) * 2).
    fireEvent.pointerMove(handle, { clientX: 300, clientY: 200, pointerId: 1 });

    await waitFor(() => {
      expect(tableButtonFor(handle).style.width).toBe('34%');
      expect(tableButtonFor(handle).style.height).toBe('24%');
    });

    fireEvent.pointerUp(handle, { clientX: 300, clientY: 200, pointerId: 1 });

    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenCalledWith(
        expect.objectContaining({ id: 't-1', width: 34, height: 24 }),
      ),
    );
  });

  it('keeps a circular table square when the drag is wider than it is tall', async () => {
    const table = makeTable({ shape: 'circle', width: 8, height: 8 });
    const handle = await enterArrangeWithSelection(table);

    fireEvent.pointerDown(handle, { clientX: 100, clientY: 100, pointerId: 1 });
    fireEvent.pointerMove(handle, { clientX: 300, clientY: 130, pointerId: 1 });

    // Width lands on 34, height on 8 — the circle branch takes the LARGER of the
    // two so the shape stays a circle rather than becoming an ellipse.
    await waitFor(() => {
      expect(tableButtonFor(handle).style.width).toBe('34%');
      expect(tableButtonFor(handle).style.height).toBe('34%');
    });

    fireEvent.pointerUp(handle, { clientX: 300, clientY: 130, pointerId: 1 });
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenCalledWith(
        expect.objectContaining({ id: 't-1', width: 34, height: 34 }),
      ),
    );
  });

  it('restores the previous dimensions when the resize write is refused', async () => {
    const table = makeTable({ shape: 'rectangle', width: 8, height: 8 });
    const handle = await enterArrangeWithSelection(table);
    // Selecting the table in arrange mode goes through the DRAG handlers, which
    // persist the (unchanged) position once. Clear that call so the refusal below
    // provably belongs to the resize, not to the selection that preceded it.
    mockUpdateTable.mockClear();
    mockUpdateTable.mockRejectedValueOnce(new Error('database is locked'));

    fireEvent.pointerDown(handle, { clientX: 100, clientY: 100, pointerId: 1 });
    fireEvent.pointerMove(handle, { clientX: 300, clientY: 200, pointerId: 1 });
    await waitFor(() => expect(tableButtonFor(handle).style.width).toBe('34%'));

    fireEvent.pointerUp(handle, { clientX: 300, clientY: 200, pointerId: 1 });

    // The screen already showed the new size; a refused write must put the plan
    // back to what the backend holds instead of leaving an unsaved resize visible.
    await waitFor(() => {
      expect(tableButtonFor(handle).style.width).toBe('8%');
      expect(tableButtonFor(handle).style.height).toBe('8%');
    });
    expect(mockUpdateTable).toHaveBeenCalledTimes(1);
  });

  // ── Section delete consent ─────────────────────────────────────────────

  async function openManageSections(sections: string[], tables: Table[]) {
    mockListTables.mockResolvedValue(tables);
    mockListSections.mockResolvedValue(sections);
    renderScreen();
    await waitFor(() => expect(screen.getByText(tables[0]!.name)).toBeDefined());
    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
  }

  it('deletes a section only after the consent dialog is confirmed, moving its tables to Main', async () => {
    await openManageSections(
      ['Main', 'Patio'],
      [makeTable({ id: 't-1', name: 'Table 1' }), makeTable({ id: 't-2', name: 'Table 2', section: 'Patio', sort_order: 2 })],
    );

    await userEvent.click(await screen.findByTestId('tables-delete-section-Patio'));

    // The consent step must NAME the section and say where its tables go — the
    // ConfirmDialog message is built from the same FTL string the old OS dialog used.
    await waitFor(() => {
      // Fluent isolates the interpolated name with bidi marks (⁨Patio⁩), so the
      // section name is asserted separately from the sentence around it.
      expect(document.body.textContent).toContain('Delete section');
      expect(document.body.textContent).toContain('Tables in this section will be moved to Main.');
    });
    // Consent is only a question: nothing has been written yet.
    expect(mockUpdateTable).not.toHaveBeenCalled();
    expect(mockSetSetting).not.toHaveBeenCalled();

    await userEvent.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => {
      expect(mockUpdateTable).toHaveBeenCalledWith(
        expect.objectContaining({ id: 't-2', section: 'Main' }),
      );
      expect(mockSetSetting).toHaveBeenCalledWith(
        MOCK_SESSION_TOKEN,
        'restaurant.table_sections',
        JSON.stringify(['Main']),
      );
    });
    // The name is wrapped in bidi isolation marks by Fluent, so only the sentence
    // around it is matched literally.
    await waitFor(() => expect(document.body.textContent).toContain('Deleted section'));
  });

  it('leaves the section and its tables alone when the consent is cancelled', async () => {
    await openManageSections(
      ['Main', 'Patio'],
      [makeTable({ id: 't-1', name: 'Table 1' }), makeTable({ id: 't-2', name: 'Table 2', section: 'Patio', sort_order: 2 })],
    );

    await userEvent.click(await screen.findByTestId('tables-delete-section-Patio'));
    await userEvent.click(await screen.findByTestId('confirm-dialog-cancel'));

    await waitFor(() => expect(screen.queryByTestId('confirm-dialog-cancel')).toBeNull());
    expect(mockUpdateTable).not.toHaveBeenCalled();
    expect(mockSetSetting).not.toHaveBeenCalled();
    // The row is still there, so the operator can change their mind again.
    expect(screen.getByTestId('tables-delete-section-Patio')).toBeDefined();
  });

  // ── Empty destinations ─────────────────────────────────────────────────

  it('says no table can receive the tab instead of offering an empty select', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-move-table-btn'));

    expect(await screen.findByText('No available tables to move to.')).toBeDefined();
    expect(screen.queryByTestId('tables-move-confirm-btn')).toBeNull();

    await userEvent.click(within(topDialog()).getByText('Close'));
    await waitFor(() => expect(screen.queryByText('No available tables to move to.')).toBeNull());
  });

  it('says no other tab can be merged when the other tables have no bill', async () => {
    const occupied = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const other = makeTable({ id: 't-2', name: 'Table 2', status: 'occupied', sort_order: 2 });
    mockListTables.mockResolvedValue([occupied, other]);
    mockListOpenBills.mockResolvedValue([makeBill()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);

    await userEvent.click(await screen.findByTestId('tables-merge-table-btn'));

    expect(
      await screen.findByText('No other occupied tables with active tabs to merge with.'),
    ).toBeDefined();
    expect(screen.queryByTestId('tables-merge-confirm-btn')).toBeNull();
  });

  it('closes the move and merge dialogs on Cancel without writing anything', async () => {
    const source = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const dest = makeTable({ id: 't-2', name: 'Table 2', status: 'available', sort_order: 2 });
    const third = makeTable({ id: 't-3', name: 'Table 3', status: 'occupied', sort_order: 3 });
    mockListTables.mockResolvedValue([source, dest, third]);
    mockListOpenBills.mockResolvedValue([
      makeBill({ id: 'bill-1', label: 'Table 1' }),
      makeBill({ id: 'bill-3', label: 'Table 3', total_minor: 10000 }),
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);

    await userEvent.click(await screen.findByTestId('tables-move-table-btn'));
    await userEvent.click(within(topDialog()).getByText('Cancel'));
    await waitFor(() => expect(screen.queryByTestId('tables-move-confirm-btn')).toBeNull());

    await userEvent.click(await screen.findByTestId('tables-merge-table-btn'));
    await userEvent.click(within(topDialog()).getByText('Cancel'));
    await waitFor(() => expect(screen.queryByTestId('tables-merge-confirm-btn')).toBeNull());

    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
    expect(mockReleaseTable).not.toHaveBeenCalled();
  });

  // ── Modal dismissal: Manage Sections, Add Table, Reserve ───────────────

  it('closes Manage Sections from its X and from its footer button', async () => {
    await openManageSections(['Main'], [makeTable({ id: 't-1', name: 'Table 1' })]);
    await waitFor(() => expect(screen.getByTestId('tables-manage-sections-btn')).toBeDefined());

    await clickModalX(topDialog());
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
    await userEvent.click(within(topDialog()).getByText('Close'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('saves a new table into the section chip, capacity and shape the operator picked', async () => {
    mockListTables.mockResolvedValue([makeTable({ id: 't-1', name: 'Table 1' })]);
    mockListSections.mockResolvedValue(['Main', 'Patio']);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());

    await userEvent.click(screen.getByTestId('tables-add-table-btn'));
    const dialog = await screen.findByRole('dialog');

    await userEvent.type(document.getElementById('table-modal-name')!, 'Table 2');
    // The chip is the fast path for an existing section; typing over it would
    // prove nothing about the control the operator actually taps.
    await userEvent.click(within(dialog).getByRole('button', { name: 'Patio' }));
    fireEvent.change(document.getElementById('table-modal-capacity')!, { target: { value: '6' } });
    fireEvent.change(document.getElementById('table-modal-shape')!, { target: { value: 'booth' } });

    await userEvent.click(within(dialog).getByText('Save Table'));

    await waitFor(() => {
      expect(mockCreateTable).toHaveBeenCalledWith(
        expect.objectContaining({
          name: 'Table 2',
          section: 'Patio',
          capacity: 6,
          shape: 'booth',
          width: 18,
          height: 14,
          status: 'available',
          sort_order: 2,
        }),
      );
    });
  });

  it('closes the Add Table form from its X and from its Cancel button', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByTestId('tables-add-table-btn')).toBeDefined());

    await userEvent.click(screen.getByTestId('tables-add-table-btn'));
    await waitFor(() => expect(document.getElementById('table-modal-name')).not.toBeNull());
    await clickModalX(topDialog());
    await waitFor(() => expect(document.getElementById('table-modal-name')).toBeNull());

    await userEvent.click(screen.getByTestId('tables-add-table-btn'));
    await waitFor(() => expect(document.getElementById('table-modal-name')).not.toBeNull());
    await userEvent.click(within(topDialog()).getByText('Cancel'));
    await waitFor(() => expect(document.getElementById('table-modal-name')).toBeNull());

    expect(mockCreateTable).not.toHaveBeenCalled();
  });

  it('closes the reserve form from its X and from its Cancel button', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-open-reserve-btn'));
    await waitFor(() => expect(document.getElementById('reserve-modal-name')).not.toBeNull());
    await clickModalX(topDialog());
    await waitFor(() => expect(document.getElementById('reserve-modal-name')).toBeNull());

    await userEvent.click(screen.getByTestId('tables-open-reserve-btn'));
    await waitFor(() => expect(document.getElementById('reserve-modal-name')).not.toBeNull());
    await userEvent.click(within(topDialog()).getByText('Cancel'));
    await waitFor(() => expect(document.getElementById('reserve-modal-name')).toBeNull());

    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockUpdateTableStatus).not.toHaveBeenCalled();
  });

  // ── Add Section: the duplicate and the refused write ───────────────────

  it('refuses a duplicate section name without rewriting the stored list', async () => {
    await openManageSections(['Main'], [makeTable({ id: 't-1', name: 'Table 1' })]);
    const input = (await screen.findByTestId('tables-new-section-input')) as HTMLInputElement;

    await userEvent.type(input, 'Main');
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));

    // A duplicate is a selection, not a write: it switches the active section and
    // clears the field so the same name is not added twice.
    await waitFor(() => expect(input.value).toBe(''));
    expect(mockSetSetting).not.toHaveBeenCalled();
    expect(screen.getAllByText('Main').length).toBeGreaterThan(0);
  });

  it('adds a new section and reports the failure when the settings write is refused', async () => {
    mockSetSetting.mockRejectedValueOnce(new Error('settings locked'));
    await openManageSections(['Main'], [makeTable({ id: 't-1', name: 'Table 1' })]);
    const input = (await screen.findByTestId('tables-new-section-input')) as HTMLInputElement;

    await userEvent.type(input, 'Patio');
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));

    await waitFor(() =>
      expect(mockSetSetting).toHaveBeenCalledWith(
        MOCK_SESSION_TOKEN,
        'restaurant.table_sections',
        JSON.stringify(['Main', 'Patio']),
      ),
    );
    // The field keeps its text so the operator can retry without retyping.
    await waitFor(() => expect(input.value).toBe('Patio'));
    expect(await screen.findByText('Could not update this table.')).toBeDefined();
  });

  // ── Detail panel: print the tab, seat a reservation, release a table ────

  it('prints the held tab as a bill and reports success', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    mockGetHeldCart.mockResolvedValue({
      id: 'bill-1',
      label: 'Table 1',
      cart_data: JSON.stringify({
        lines: [
          { sku: 'SKU-1', name: 'Mie Goreng', qty: 1, unit_price: { minor_units: 25000, currency: 'IDR' } },
        ],
      }),
      item_count: 1,
      total_minor: 25000,
      currency: 'IDR',
      created_at: '2026-10-12T00:00:00Z',
      bill_type: 'open_bill',
      customer_name: null,
      deduction_location_id: null,
    });
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-print-bill-btn'));

    await waitFor(() => {
      expect(mockGetHeldCart).toHaveBeenCalledWith('bill-1');
      expect(mockPrintSalesReceipt).toHaveBeenCalledTimes(1);
      // The mock wrapper drops the session token, so the receipt is the first arg.
      const receipt = mockPrintSalesReceipt.mock.calls[0]![0];
      expect(receipt).toEqual(
        expect.objectContaining({
          tableNumber: 'Table 1',
          receiptNumber: expect.stringMatching(/^CHECK-1-/),
        }),
      );
    });
    await waitFor(() => expect(document.body.textContent).toContain('Bill printed for'));
  });

  it('still prints when the stored tab is not valid JSON, falling back to the stored total', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    mockGetHeldCart.mockResolvedValue({
      id: 'bill-1',
      label: 'Table 1',
      cart_data: 'not json at all',
      item_count: 1,
      total_minor: 25000,
      currency: 'IDR',
      created_at: '2026-10-12T00:00:00Z',
      bill_type: 'open_bill',
      customer_name: null,
      deduction_location_id: null,
    });
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-print-bill-btn'));

    await waitFor(() => expect(mockPrintSalesReceipt).toHaveBeenCalledTimes(1));
    // No line prices means no breakdown to reconcile, so subtotal == stored total.
    const receipt = mockPrintSalesReceipt.mock.calls[0]![0];
    expect(receipt).toEqual(
      expect.objectContaining({ subtotal: { minorUnits: 25000, currency: 'IDR' } }),
    );
  });

  it('reports a failed bill print and says nothing was printed', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    mockGetHeldCart.mockResolvedValue(null);
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-print-bill-btn'));

    await waitFor(() => expect(document.body.textContent).toContain('Failed to print bill'));
    expect(mockPrintSalesReceipt).not.toHaveBeenCalled();
  });

  it('seats a reservation by recreating its tab before deleting the reservation bill', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'reserved' });
    mockListOpenBills.mockResolvedValue([makeBill({ customer_name: 'Dr. Alice' })]);
    mockGetHeldCart.mockResolvedValue({
      id: 'bill-1',
      label: 'Table 1 · Res: Dr. Alice [4p]',
      cart_data: JSON.stringify({
        lines: [{ sku: 'SKU-1', name: 'Mie Goreng', qty: 1, unit_price: { minor_units: 25000, currency: 'IDR' } }],
        partySize: 4,
        notes: 'Window seat',
        phone: '08123456789',
      }),
      item_count: 1,
      total_minor: 25000,
      currency: 'IDR',
      created_at: '2026-10-12T00:00:00Z',
      bill_type: 'open_bill',
      customer_name: 'Dr. Alice',
      deduction_location_id: null,
    });
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-seat-guests-btn'));

    await waitFor(() => {
      expect(mockHoldCart).toHaveBeenCalledWith(
        expect.objectContaining({
          customer_name: 'Dr. Alice',
          cart_data: expect.stringContaining('"guestCount":"4"'),
        }),
      );
      expect(mockDeleteHeldCart).toHaveBeenCalledWith('bill-1');
      expect(mockUpdateTableStatus).toHaveBeenCalledWith(MOCK_SESSION_TOKEN, 't-1', 'occupied');
    });
    await waitFor(() => expect(document.body.textContent).toContain('Guests seated at'));
  });

  it('marks the table available when seating cannot hold the occupied status', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'reserved' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    mockGetHeldCart.mockResolvedValue({
      id: 'bill-1',
      label: 'Table 1',
      cart_data: JSON.stringify({ lines: [] }),
      item_count: 0,
      total_minor: 0,
      currency: 'IDR',
      created_at: '2026-10-12T00:00:00Z',
      bill_type: 'open_bill',
      customer_name: null,
      deduction_location_id: null,
    });
    mockUpdateTableStatus
      .mockRejectedValueOnce(new Error('no active sale'))
      .mockResolvedValueOnce(makeTable({ id: 't-1', status: 'available' }));
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-seat-guests-btn'));

    // TBL-01: 'occupied' without an active sale is rejected, so the fallback must
    // park the bill against an AVAILABLE table rather than leave it reserved.
    await waitFor(() => {
      expect(mockUpdateTableStatus).toHaveBeenNthCalledWith(1, MOCK_SESSION_TOKEN, 't-1', 'occupied');
      expect(mockUpdateTableStatus).toHaveBeenNthCalledWith(2, MOCK_SESSION_TOKEN, 't-1', 'available');
    });
    await waitFor(() => expect(document.body.textContent).toContain('Guests seated at'));
  });

  it('refuses to seat a party when the reservation cannot be read, before any write', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'reserved' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    mockGetHeldCart.mockRejectedValue(new Error('held cart read failed'));
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-seat-guests-btn'));

    await waitFor(() =>
      expect(document.body.textContent).toContain('Could not read this reservation'),
    );
    // RESERVATION-SEAT-READ-FAILS-OPEN-01: a failed read is not an empty booking.
    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
  });

  it('releases an occupied table only after the release banner is confirmed', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    await openDetail(table);

    await userEvent.click(screen.getByText('Release'));
    await waitFor(() => expect(document.body.textContent).toContain('Table has an active tab'));
    await userEvent.click(screen.getByText('Cancel'));
    await waitFor(() => expect(document.body.textContent).not.toContain('Table has an active tab'));
    expect(mockReleaseTable).not.toHaveBeenCalled();

    await userEvent.click(screen.getByText('Release'));
    await userEvent.click(await screen.findByText('Confirm Release'));

    await waitFor(() =>
      expect(mockReleaseTable).toHaveBeenCalledWith(MOCK_SESSION_TOKEN, 't-1'),
    );
  });

  // ── Arrange inspector size steps ───────────────────────────────────────

  it('steps an arranged table size down and back up, one even percent at a time', async () => {
    const table = makeTable({ shape: 'rectangle', width: 8, height: 8 });
    await enterArrangeWithSelection(table);

    await userEvent.click(screen.getByTestId('tables-arrange-width-dec'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', width: 6, height: 8 }),
      ),
    );

    await userEvent.click(screen.getByTestId('tables-arrange-height-dec'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', width: 6, height: 6 }),
      ),
    );

    await userEvent.click(screen.getByTestId('tables-arrange-height-inc'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', width: 6, height: 8 }),
      ),
    );
  });

  // ── Move and Merge: destination choice and both dismissals ─────────────

  it('lets the operator pick a destination and close the move dialog from its X', async () => {
    const source = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const first = makeTable({ id: 't-2', name: 'Table 2', status: 'available', sort_order: 2 });
    const second = makeTable({ id: 't-3', name: 'Table 3', status: 'available', sort_order: 3 });
    mockListTables.mockResolvedValue([source, first, second]);
    mockListOpenBills.mockResolvedValue([makeBill()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);

    await userEvent.click(await screen.findByTestId('tables-move-table-btn'));
    const select = document.getElementById('tables-move-dest-select') as HTMLSelectElement;
    // The dialog preselects the first free table; choosing the second is the
    // path that proves the select is wired, not just rendered.
    fireEvent.change(select, { target: { value: 't-3' } });
    await waitFor(() => expect(select.value).toBe('t-3'));

    await clickModalX(topDialog());
    await waitFor(() => expect(screen.queryByTestId('tables-move-confirm-btn')).toBeNull());
    expect(mockHoldCart).not.toHaveBeenCalled();
  });

  it('lets the operator pick a merge target and cancel from the footer', async () => {
    const source = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const otherA = makeTable({ id: 't-2', name: 'Table 2', status: 'occupied', sort_order: 2 });
    const otherB = makeTable({ id: 't-3', name: 'Table 3', status: 'occupied', sort_order: 3 });
    mockListTables.mockResolvedValue([source, otherA, otherB]);
    mockListOpenBills.mockResolvedValue([
      makeBill({ id: 'bill-1', label: 'Table 1' }),
      makeBill({ id: 'bill-2', label: 'Table 2', total_minor: 10000 }),
      makeBill({ id: 'bill-3', label: 'Table 3', total_minor: 15000 }),
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);

    await userEvent.click(await screen.findByTestId('tables-merge-table-btn'));
    const select = document.getElementById('tables-merge-dest-select') as HTMLSelectElement;
    fireEvent.change(select, { target: { value: 't-3' } });
    await waitFor(() => expect(select.value).toBe('t-3'));

    await userEvent.click(within(topDialog()).getByText('Cancel'));
    await waitFor(() => expect(screen.queryByTestId('tables-merge-confirm-btn')).toBeNull());
    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
  });

  // ── Remaining small branches ───────────────────────────────────────────

  it('carries the party size the operator typed into the reservation payload', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    await openDetail(table);
    await userEvent.click(await screen.findByTestId('tables-open-reserve-btn'));

    await userEvent.type(document.getElementById('reserve-modal-name')!, 'Party of Three');
    fireEvent.change(document.getElementById('reserve-modal-party')!, { target: { value: '3' } });
    await userEvent.click(screen.getByTestId('tables-reserve-confirm-btn'));

    await waitFor(() => {
      const args = mockHoldCart.mock.calls[0]![0] as { label: string; cart_data: string };
      expect(args.label).toContain('[3p]');
      expect(JSON.parse(args.cart_data)).toEqual(expect.objectContaining({ partySize: 3 }));
    });
  });

  it('saves a table into a section name typed by hand and adds it to the chips', async () => {
    mockListTables.mockResolvedValue([makeTable({ id: 't-1', name: 'Table 1' })]);
    mockListSections.mockResolvedValue(['Main']);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());

    await userEvent.click(screen.getByTestId('tables-add-table-btn'));
    await userEvent.type(document.getElementById('table-modal-name')!, 'Table 2');
    fireEvent.change(document.getElementById('table-modal-section')!, { target: { value: 'Teras' } });
    await userEvent.click(within(topDialog()).getByText('Save Table'));

    await waitFor(() =>
      expect(mockCreateTable).toHaveBeenCalledWith(
        expect.objectContaining({ name: 'Table 2', section: 'Teras' }),
      ),
    );
    // A new section name is added to the chips, not silently dropped.
    // The chip carries its table count in the same button ("Teras1"), so the name
    // is matched on the label element rather than the button's accessible name.
    await waitFor(() => {
      const chips = document.querySelector('.tables-sections');
      expect(chips?.textContent).toContain('Teras');
    });
  });

  it('offers a way back to All from the empty-section state', async () => {
    mockListTables.mockResolvedValue([makeTable({ id: 't-1', name: 'Table 1' })]);
    mockListSections.mockResolvedValue(['Main', 'Patio']);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());

    const chips = document.querySelector('.tables-sections')!;
    await userEvent.click(within(chips as HTMLElement).getByText('Patio'));

    // Patio has no tables, so the FILTERED empty message renders — and its All
    // button is the only control that can undo the filter from inside the plan.
    await waitFor(() => expect(screen.getByText('No tables in this section.')).toBeDefined());
    const empty = document.querySelector('.tables-empty')!;
    await userEvent.click(within(empty as HTMLElement).getByText('All'));
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
  });

  it('backs out of a table delete from the confirmation banner', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-delete-table-btn'));
    await waitFor(() =>
      expect(document.body.textContent).toContain('Are you sure you want to delete table'),
    );
    await userEvent.click(screen.getByText('Cancel'));

    await waitFor(() =>
      expect(document.body.textContent).not.toContain('Are you sure you want to delete table'),
    );
    expect(mockDeleteTable).not.toHaveBeenCalled();
  });

  it('cancels a section rename without writing the settings', async () => {
    await openManageSections(['Main'], [makeTable({ id: 't-1', name: 'Table 1' })]);

    await userEvent.click(await screen.findByTestId('tables-rename-section-Main'));
    const editRow = document.querySelector('.tables-manage-section-edit-row');
    expect(editRow).not.toBeNull();
    await userEvent.click(within(editRow as HTMLElement).getByText('Cancel'));

    await waitFor(() =>
      expect(document.querySelector('.tables-manage-section-edit-row')).toBeNull(),
    );
    expect(mockSetSetting).not.toHaveBeenCalled();
    expect(screen.getByTestId('tables-rename-section-Main')).toBeDefined();
  });

  it('closes the empty merge dialog from its X and from its footer button', async () => {
    const occupied = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const other = makeTable({ id: 't-2', name: 'Table 2', status: 'occupied', sort_order: 2 });
    mockListTables.mockResolvedValue([occupied, other]);
    mockListOpenBills.mockResolvedValue([makeBill()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);

    await userEvent.click(await screen.findByTestId('tables-merge-table-btn'));
    await waitFor(() =>
      expect(document.body.textContent).toContain('No other occupied tables with active tabs'),
    );
    await clickModalX(topDialog());
    await waitFor(() =>
      expect(document.body.textContent).not.toContain('No other occupied tables with active tabs'),
    );

    await userEvent.click(screen.getByTestId('tables-merge-table-btn'));
    await waitFor(() =>
      expect(document.body.textContent).toContain('No other occupied tables with active tabs'),
    );
    await userEvent.click(within(topDialog()).getByText('Close'));
    await waitFor(() =>
      expect(document.body.textContent).not.toContain('No other occupied tables with active tabs'),
    );
  });
});
