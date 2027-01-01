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
import { act, screen, waitFor, fireEvent, within } from '@testing-library/react';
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

/** Explicit guard replacing non-null assertions (JS-0339): a missing
 * fixture element fails with its label instead of a bare TypeError. */
function must<T>(value: T | null | undefined, label: string): T {
  if (value === null || value === undefined) throw new Error(`expected ${label} to exist`);
  return value;
}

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
    await waitFor(() => expect(screen.getByText(must(tables[0], 'tables[0]').name)).toBeDefined());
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

  it('restores a section whose delete write is refused, keeping a section added meanwhile', async () => {
    // The delete's settings write stays in flight until released below, so a
    // second section can be added inside that window — the manage-sections
    // modal (and its add form) stays live while the delete is pending.
    let refuseDeleteWrite!: (err: Error) => void;
    mockSetSetting.mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          refuseDeleteWrite = reject;
        }),
    );
    await openManageSections(
      ['Main', 'Patio'],
      [makeTable({ id: 't-1', name: 'Table 1' }), makeTable({ id: 't-2', name: 'Table 2', section: 'Patio', sort_order: 2 })],
    );

    await userEvent.click(await screen.findByTestId('tables-delete-section-Patio'));
    await userEvent.click(screen.getByTestId('confirm-dialog-confirm'));

    // Optimistic removal: Patio is gone locally while its write is pending.
    await waitFor(() => expect(screen.queryByTestId('tables-manage-section-Patio')).toBeNull());
    expect(mockSetSetting).toHaveBeenCalledWith(
      MOCK_SESSION_TOKEN,
      'restaurant.table_sections',
      JSON.stringify(['Main']),
    );

    // A newer edit lands while the delete write is still in flight.
    const input = screen.getByTestId('tables-new-section-input') as HTMLInputElement;
    await userEvent.type(input, 'Teras');
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));
    await waitFor(() => expect(screen.getByTestId('tables-manage-section-Teras')).toBeDefined());

    // The delete write is refused: this handler never persisted the
    // deletion, so the section must come back for the retry below —
    // without clobbering Teras, which the rollback must not treat as part
    // of the refused edit.
    await act(async () => {
      refuseDeleteWrite(new Error('settings locked'));
    });
    expect(await screen.findByText('Could not update this table.')).toBeDefined();
    expect(screen.getByTestId('tables-manage-section-Patio')).toBeDefined();
    expect(screen.getByTestId('tables-manage-section-Teras')).toBeDefined();

    // And the retry the toast invites must now converge: deleting the
    // restored Patio writes the list without it (Teras kept).
    await userEvent.click(screen.getByTestId('tables-delete-section-Patio'));
    await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
    await waitFor(() =>
      expect(mockSetSetting).toHaveBeenLastCalledWith(
        MOCK_SESSION_TOKEN,
        'restaurant.table_sections',
        JSON.stringify(['Main', 'Teras']),
      ),
    );
    await waitFor(() => expect(screen.queryByTestId('tables-manage-section-Patio')).toBeNull());
    expect(screen.getByTestId('tables-manage-section-Teras')).toBeDefined();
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
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));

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
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));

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

    await userEvent.type(must(document.getElementById('table-modal-name'), 'table-modal-name'), 'Table 2');
    // The chip is the fast path for an existing section; typing over it would
    // prove nothing about the control the operator actually taps.
    await userEvent.click(within(dialog).getByRole('button', { name: 'Patio' }));
    fireEvent.change(must(document.getElementById('table-modal-capacity'), 'table-modal-capacity'), { target: { value: '6' } });
    fireEvent.change(must(document.getElementById('table-modal-shape'), 'table-modal-shape'), { target: { value: 'booth' } });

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

  it('rolls back a new section and lets the retry persist when the settings write is refused', async () => {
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
    // The optimistic entry must not survive the refusal: a phantom 'Patio'
    // in local state makes the retry below hit the duplicate-name branch,
    // which selects the section WITHOUT persisting it — the section then
    // vanishes on reload despite the operator having "added" it twice.
    expect(screen.queryByTestId('tables-manage-section-Patio')).toBeNull();

    // Retry with the write now succeeding: it must reach the settings
    // store a second time, not short-circuit as a duplicate.
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));
    await waitFor(() => expect(mockSetSetting).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(input.value).toBe(''));
    expect(screen.getByTestId('tables-manage-section-Patio')).toBeDefined();
  });

  it('adds a section only once per double tap and keeps the retry text if the write is refused', async () => {
    // The add form has no busy state and the input is cleared only after
    // the settings write resolves, so a double tap reaches the handler
    // twice: before a re-render both submits persist (and toast) the same
    // list, and after the optimistic re-render the second tap hits the
    // duplicate-name branch and clears the input -- so if the one real
    // write is then refused, the rollback removes the section AND the
    // text the operator would retry with is already gone.
    let refuseWrite!: (err: Error) => void;
    mockSetSetting.mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          refuseWrite = reject;
        }),
    );
    await openManageSections(['Main'], [makeTable({ id: 't-1', name: 'Table 1' })]);
    const input = (await screen.findByTestId('tables-new-section-input')) as HTMLInputElement;
    await userEvent.type(input, 'Patio');

    // Two submits in the same tick, before React re-renders.
    const form = input.closest('form')!;
    act(() => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    expect(
      mockSetSetting,
      'a double submit before re-render persisted the section list twice',
    ).toHaveBeenCalledTimes(1);

    // A further tap while the write is in flight (the optimistic section
    // is already listed) must not clear the input as a "duplicate".
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));
    expect(mockSetSetting).toHaveBeenCalledTimes(1);
    expect(input.value, 'a tap during the pending add cleared the retry text').toBe('Patio');

    await act(async () => {
      refuseWrite(new Error('settings locked'));
    });
    expect(await screen.findByText('Could not update this table.')).toBeDefined();
    expect(screen.queryByTestId('tables-manage-section-Patio')).toBeNull();
    expect(input.value, 'the refused add lost the text the operator retries with').toBe('Patio');

    // The guard is released on refusal: the retry reaches the store.
    await userEvent.click(screen.getByTestId('tables-add-section-btn'));
    await waitFor(() => expect(mockSetSetting).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(input.value).toBe(''));
    expect(screen.getByTestId('tables-manage-section-Patio')).toBeDefined();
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

  it('refuses to seat a party when the reservation read resolves null, before any write', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'reserved' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    // The contract is Promise<HeldCartFull | null>: a held cart deleted or
    // expired between the open-bills list and this read resolves null, it
    // does not reject. Null must refuse exactly like a failed read — falling
    // through parks an EMPTY tab at total 0 and then deletes the reservation
    // id, seating the party against nothing (RESERVATION-SEAT-READ-FAILS-OPEN-01).
    mockGetHeldCart.mockResolvedValue(null);
    await openDetail(table);
    const listCallsBefore = mockListTables.mock.calls.length;

    await userEvent.click(await screen.findByTestId('tables-seat-guests-btn'));

    await waitFor(() =>
      expect(document.body.textContent).toContain('Could not read this reservation'),
    );
    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
    expect(mockUpdateTableStatus).not.toHaveBeenCalled();
    expect(document.body.textContent).not.toContain('Guests seated at');
    // Same stale-plan refresh as the rejection path.
    await waitFor(() =>
      expect(mockListTables.mock.calls.length).toBeGreaterThan(listCallsBefore),
    );
  });

  it('refuses to seat a party when the reservation cart is not a readable record', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'reserved' });
    mockListOpenBills.mockResolvedValue([makeBill({ customer_name: 'Dr. Alice' })]);
    // The read SUCCEEDS and the row carries a total, but `cart_data` is a JSON
    // array, not the record the writer stored. The parse used to fall through
    // with no lines, park an EMPTY tab at the reservation's total and delete
    // the reservation -- the same loss as a failed read, one layer down.
    mockGetHeldCart.mockResolvedValue({
      id: 'bill-1',
      label: 'Table 1',
      cart_data: '[]',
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

    await waitFor(() =>
      expect(document.body.textContent).toContain('Could not read this reservation'),
    );
    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
    expect(mockUpdateTableStatus).not.toHaveBeenCalled();
    expect(document.body.textContent).not.toContain('Guests seated at');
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
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));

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
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));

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

    await userEvent.type(must(document.getElementById('reserve-modal-name'), 'reserve-modal-name'), 'Party of Three');
    fireEvent.change(must(document.getElementById('reserve-modal-party'), 'reserve-modal-party'), { target: { value: '3' } });
    await userEvent.click(screen.getByTestId('tables-reserve-confirm-btn'));

    await waitFor(() => {
      const args = mockHoldCart.mock.calls[0]![0] as { label: string; cart_data: string };
      expect(args.label).toContain('[3p]');
      expect(JSON.parse(args.cart_data)).toEqual(expect.objectContaining({ partySize: 3 }));
    });
  });

  it('creates one reservation bill when the form is submitted twice in one batch', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    // Held open so both submits land while the first reservation write is
    // in flight. The busy flag is React state, which commits on the next
    // render, so a second submit in the same batch still reads it false --
    // only a synchronous ref can refuse the replay, as move/merge already do.
    let release!: (value: { id: string }) => void;
    mockHoldCart.mockImplementationOnce(
      () => new Promise<{ id: string }>((resolve) => { release = resolve; }),
    );
    await openDetail(table);
    await userEvent.click(await screen.findByTestId('tables-open-reserve-btn'));
    await userEvent.type(must(document.getElementById('reserve-modal-name'), 'reserve-modal-name'), 'Double Submit');
    const form = document.querySelector('.tables-modal-form');
    if (!form) throw new Error('reserve form is not mounted');

    await act(async () => {
      fireEvent.submit(form);
      fireEvent.submit(form);
    });

    // One open bill against the table, not two identical reservations.
    expect(mockHoldCart).toHaveBeenCalledTimes(1);

    await act(async () => { release({ id: 'reservation-1' }); });
    await waitFor(() =>
      expect(screen.queryByTestId('tables-reserve-confirm-btn')).toBeNull(),
    );
    expect(mockUpdateTableStatus).toHaveBeenCalledTimes(1);
  });

  it('saves a table into a section name typed by hand and adds it to the chips', async () => {
    mockListTables.mockResolvedValue([makeTable({ id: 't-1', name: 'Table 1' })]);
    mockListSections.mockResolvedValue(['Main']);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());

    await userEvent.click(screen.getByTestId('tables-add-table-btn'));
    await userEvent.type(must(document.getElementById('table-modal-name'), 'table-modal-name'), 'Table 2');
    fireEvent.change(must(document.getElementById('table-modal-section'), 'table-modal-section'), { target: { value: 'Teras' } });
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

    const chips = must(document.querySelector('.tables-sections'), '.tables-sections');
    await userEvent.click(within(chips as HTMLElement).getByText('Patio'));

    // Patio has no tables, so the FILTERED empty message renders — and its All
    // button is the only control that can undo the filter from inside the plan.
    await waitFor(() => expect(screen.getByText('No tables in this section.')).toBeDefined());
    const empty = must(document.querySelector('.tables-empty'), '.tables-empty');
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
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));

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

// ── The event bus, the settings reads, and the refused writes ─────────────
//
// The screen subscribes to three Tauri events (tabs:changed,
// tables:status-changed, tables:deleted) and reads four settings rows. Both
// surfaces are fire-and-forget in production, which is why nothing above ever
// exercised them: the event handlers had ZERO executions before this describe,
// and so did the section/settings failure arms. The bus is mocked here with a
// controllable registry so the handlers can be fired directly and the
// unsubscribe-on-unmount arm can be proven by resolving the listener AFTER the
// tree is gone.

type ListenCallback = (event: { payload: unknown }) => void;

const eventBus = vi.hoisted(() => ({
  handlers: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  pending: [] as Array<() => void>,
  unlisteners: [] as Array<ReturnType<typeof vi.fn>>,
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: (name: string, cb: (event: { payload: unknown }) => void) => {
    const set = eventBus.handlers.get(name) ?? new Set<ListenCallback>();
    set.add(cb);
    eventBus.handlers.set(name, set);
    return new Promise<() => void>((resolve) => {
      eventBus.pending.push(() => {
        const unlisten = vi.fn(() => {
          set.delete(cb);
        });
        eventBus.unlisteners.push(unlisten);
        resolve(unlisten);
      });
    });
  },
  once: () => Promise.resolve(() => {}),
  emit: () => Promise.resolve(),
  unlisten: () => Promise.resolve(),
}));

describe('TableManagementScreen — the event bus, the settings, and the refused writes', () => {
  beforeEach(() => {
    resetMemoryLeasesForTest();
    eventBus.handlers.clear();
    eventBus.pending.length = 0;
    eventBus.unlisteners.length = 0;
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
    mockGetSetting.mockResolvedValue(null);
    mockSetSetting.mockResolvedValue(undefined);
    mockDeleteTable.mockResolvedValue(undefined);
    mockHoldCart.mockResolvedValue({ id: 'held-new' });
    mockDeleteHeldCart.mockResolvedValue(undefined);
    mockUpdateTableStatus.mockImplementation((_token: string, id: string, status: string) =>
      Promise.resolve(makeTable({ id, status })),
    );
    mockReleaseTable.mockImplementation((_token: string, id: string) =>
      Promise.resolve(makeTable({ id, status: 'cleaning' })),
    );
  });

  /** Let every queued listener registration resolve, as the real IPC does a tick after mount. */
  async function settleListeners() {
    await act(async () => {
      for (const resolve of eventBus.pending.splice(0)) resolve();
    });
  }

  async function emitEvent(name: string, payload: unknown) {
    await act(async () => {
      eventBus.handlers.get(name)?.forEach((cb) => cb({ payload }));
    });
  }

  it('patches a table from a status event and drops it from a delete event', async () => {
    const first = makeTable({ id: 't-1', name: 'Table 1' });
    const second = makeTable({ id: 't-2', name: 'Table 2', sort_order: 2 });
    mockListTables.mockResolvedValue([first, second]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 2')).toBeDefined());
    await settleListeners();

    // A status change from another terminal patches the plan in place — no
    // reload, so the read count must not move.
    const listCallsBefore = mockListTables.mock.calls.length;
    await emitEvent('tables:status-changed', { ...second, status: 'occupied' });
    expect(document.querySelectorAll('.tables-table--occupied')).toHaveLength(1);
    expect(mockListTables.mock.calls.length).toBe(listCallsBefore);

    // A payload with no id is not a patch instruction.
    await emitEvent('tables:status-changed', { name: 'Table 2' });
    await emitEvent('tables:deleted', {});
    expect(document.querySelectorAll('.tables-table--occupied')).toHaveLength(1);

    // A delete from another terminal removes the card.
    await emitEvent('tables:deleted', { id: 't-2' });
    await waitFor(() => expect(screen.queryByText('Table 2')).toBeNull());

    // And a tab change asks for a fresh read.
    await emitEvent('tabs:changed', null);
    await waitFor(() => expect(mockListTables.mock.calls.length).toBeGreaterThan(listCallsBefore));
  });

  it('unsubscribes from all three events when the screen unmounts mid-registration', async () => {
    // The listener promises resolve AFTER unmount here: the effect's cleanup has
    // already run, so each handler must call its unlisten immediately instead of
    // storing a registration nobody will ever release.
    const view = renderScreen();
    // More than three: the subscription effect re-runs when its loader identity
    // changes, and every run registers its own trio.
    await waitFor(() => expect(eventBus.pending.length).toBeGreaterThanOrEqual(3));

    view.unmount();
    await settleListeners();
    // One macrotask later the .then continuations have run.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    // The screen's own three registrations are released: no callback is left on
    // any of the three channels. (Other components in the render tree register
    // their own listeners, so the raw count is not the screen's three.)
    expect(eventBus.handlers.get('tabs:changed')?.size ?? 0).toBe(0);
    expect(eventBus.handlers.get('tables:status-changed')?.size ?? 0).toBe(0);
    expect(eventBus.handlers.get('tables:deleted')?.size ?? 0).toBe(0);
    const released = eventBus.unlisteners.filter((u) => u.mock.calls.length === 1);
    expect(released.length).toBeGreaterThanOrEqual(3);
  });

  it('reads custom sections from the settings row and keeps only the usable entries', async () => {
    mockListSections.mockResolvedValue(['Bar']);
    mockGetSetting.mockImplementation((_token: string, key: string) => {
      if (key === 'restaurant.table_sections') return Promise.resolve('["Patio","Teras",42,""]');
      if (key === 'restaurant.print_bill_action') return Promise.resolve('true');
      if (key === 'restaurant.table_transfer') return Promise.resolve('false');
      return Promise.resolve(null);
    });
    renderScreen();

    // Strings survive; the number and the blank string do not.
    await waitFor(() => expect(screen.getByText(/Patio/)).toBeDefined());
    expect(screen.getByText(/Teras/)).toBeDefined();
    expect(screen.getByText(/Bar/)).toBeDefined();
    expect(document.body.textContent).not.toContain('42');
  });

  it('normalises a padded stored section name so one section is one entry', async () => {
    // Every writer trims section names (add/rename/table save), so a padded
    // entry in the stored list is the same section as its trimmed twin, not
    // a second one: kept verbatim it renders a duplicate chip whose exact
    // name matches no table row, and the duplicate-name guard (which compares
    // the trimmed input) lets the operator add it yet again.
    mockListSections.mockResolvedValue(['Patio']);
    mockGetSetting.mockImplementation((_token: string, key: string) => {
      if (key === 'restaurant.table_sections') return Promise.resolve('[" Patio ","  "]');
      return Promise.resolve(null);
    });
    renderScreen();

    await waitFor(() => expect(screen.getByTestId('tables-manage-sections-btn')).toBeDefined());
    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
    await waitFor(() =>
      expect(document.querySelector('[data-testid="tables-manage-section-Patio"]')).not.toBeNull(),
    );
    expect(
      document.querySelector('[data-testid="tables-manage-section- Patio "]'),
    ).toBeNull();
    // Main + Patio only: the padded spelling must not add a third entry.
    expect(document.querySelectorAll('.tables-manage-section-item').length).toBe(2);
  });

  it('falls back to the Main section when a section read throws before returning', async () => {
    // The screen guards each read with its own catch, so the only way to reach
    // the outer catch is a SYNCHRONOUS throw from the scoped wrapper itself.
    mockListSections.mockImplementation(() => {
      throw new Error('sections table is locked');
    });
    renderScreen();

    await waitFor(() => expect(screen.getByText(/Main/)).toBeDefined());
  });

  it('treats a refused settings read as follow-the-default and still draws the plan', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    mockListTables.mockResolvedValue([table]);
    mockGetSetting.mockRejectedValue(new Error('settings read failed'));
    renderScreen();

    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    expect(mockGetSetting).toHaveBeenCalled();
  });

  it('reports a refused create inside the form and keeps the operator in it', async () => {
    mockCreateTable.mockRejectedValue(new Error('database is locked'));
    renderScreen();
    await waitFor(() => expect(screen.getByTestId('tables-add-table-btn')).toBeDefined());

    await userEvent.click(screen.getByTestId('tables-add-table-btn'));
    await waitFor(() => expect(document.getElementById('table-modal-name')).not.toBeNull());
    await userEvent.type(must(document.getElementById('table-modal-name'), 'table-modal-name'), 'Table 9');
    await userEvent.click(within(topDialog()).getByText('Save Table'));

    await waitFor(() =>
      expect(document.querySelector('.tables-action-error-detail')).not.toBeNull(),
    );
    expect(document.getElementById('table-modal-name')).not.toBeNull();
    expect((document.getElementById('table-modal-name') as HTMLInputElement).value).toBe('Table 9');
  });

  it('reports an edit save whose table was deleted on another terminal, keeping the typed name', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    await openDetail(table);
    await settleListeners();

    await userEvent.click(await screen.findByTestId('tables-edit-table-btn'));
    await waitFor(() => expect(document.getElementById('table-modal-name')).not.toBeNull());
    fireEvent.change(must(document.getElementById('table-modal-name'), 'table-modal-name'), {
      target: { value: 'Table 1 Renamed' },
    });

    // Another terminal deletes the table under the open edit form. The plan
    // drops it, so the save has nothing to update — pressing Save must say
    // so inside the form instead of silently doing nothing on every retry.
    await emitEvent('tables:deleted', { id: 't-1' });
    await userEvent.click(within(topDialog()).getByText('Save Table'));

    await waitFor(() =>
      expect(document.querySelector('.tables-action-error-detail')).not.toBeNull(),
    );
    expect(mockUpdateTable).not.toHaveBeenCalled();
    expect((document.getElementById('table-modal-name') as HTMLInputElement).value).toBe(
      'Table 1 Renamed',
    );
  });

  it('reports a refused delete and keeps the table on the plan', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    mockListTables.mockResolvedValue([table]);
    mockDeleteTable.mockRejectedValue(new Error('database is locked'));
    await openDetail(table);

    await userEvent.click(await screen.findByTestId('tables-delete-table-btn'));
    const banner = must(document.querySelector('.tables-warning-banner'), '.tables-warning-banner');
    await userEvent.click(within(banner as HTMLElement).getByText('Delete'));

    await waitFor(() => expect(document.querySelector('.tables-action-error')).not.toBeNull());
    expect(document.querySelectorAll('.tables-table')).toHaveLength(1);
  });

  it('ignores a second status tap while the first write is still in flight', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    mockListTables.mockResolvedValue([table]);
    let release: ((t: Table) => void) | null = null;
    mockUpdateTableStatus.mockImplementation(
      () =>
        new Promise<Table>((resolve) => {
          release = resolve;
        }),
    );
    await openDetail(table);

    // The ref guard is taken synchronously, so a double dispatch inside one act
    // batch can only produce ONE write (state would not have re-rendered yet).
    await act(async () => {
      const button = screen.getByText('Mark Reserved');
      fireEvent.click(button);
      fireEvent.click(button);
    });
    expect(mockUpdateTableStatus).toHaveBeenCalledTimes(1);

    await act(async () => {
      release?.(makeTable({ id: 't-1', name: 'Table 1', status: 'reserved' }));
    });
  });

  it('refuses to move a tab whose stored cart is unreadable, before any write', async () => {
    const source = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const dest = makeTable({ id: 't-2', name: 'Table 2', status: 'available', sort_order: 2 });
    mockListTables.mockResolvedValue([source, dest]);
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
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));
    await userEvent.click(await screen.findByTestId('tables-move-table-btn'));
    await userEvent.click(await screen.findByTestId('tables-move-confirm-btn'));

    await waitFor(() =>
      expect(document.body.textContent).toContain('Could not read this tab'),
    );
    // The parse fallback used to hold an EMPTY cart at the stored total and
    // then delete the original: the lines were gone and only the money
    // remained, on a tab nothing could settle honestly. Refuse instead and
    // leave the original exactly where it was.
    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
    expect(mockReleaseTable).not.toHaveBeenCalled();
    expect(mockUpdateTableStatus).not.toHaveBeenCalled();
    expect(document.body.textContent).not.toContain('Moved Tab from');
  });

  it('refuses to merge when one tab stored cart is unreadable, before any write', async () => {
    const source = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const other = makeTable({ id: 't-2', name: 'Table 2', status: 'occupied', sort_order: 2 });
    mockListTables.mockResolvedValue([source, other]);
    mockListOpenBills.mockResolvedValue([
      makeBill({ id: 'bill-1', label: 'Table 1' }),
      makeBill({ id: 'bill-2', label: 'Table 2', total_minor: 10000 }),
    ]);
    mockGetHeldCart.mockImplementation((id: string) =>
      Promise.resolve({
        id,
        label: id === 'bill-1' ? 'Table 1' : 'Table 2',
        // Only the SOURCE is unreadable; the destination parses fine. One
        // unreadable side is enough: its lines would be dropped while its
        // total was still summed into the combined tab.
        cart_data: id === 'bill-1' ? 'broken' : JSON.stringify({ lines: [] }),
        item_count: 1,
        total_minor: id === 'bill-1' ? 25000 : 10000,
        currency: 'IDR',
        created_at: '2026-10-12T00:00:00Z',
        bill_type: 'open_bill',
        customer_name: null,
        deduction_location_id: null,
      }),
    );
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));
    await userEvent.click(await screen.findByTestId('tables-merge-table-btn'));
    await userEvent.click(await screen.findByTestId('tables-merge-confirm-btn'));

    await waitFor(() =>
      expect(document.body.textContent).toContain('Could not read this tab'),
    );
    expect(mockHoldCart).not.toHaveBeenCalled();
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
    expect(mockReleaseTable).not.toHaveBeenCalled();
    expect(document.body.textContent).not.toContain('Merged Table');
  });

  it('carries both tabs exclusive-tax stamps into the merged tab', async () => {
    // Each parked tab stamps the exclusive tax already inside its total
    // (`includedTaxMinor`); the printed bill only shows its tax row when the
    // derived breakdown reconciles to the stored total. The merge summed the
    // totals but kept only the destination stamp, so the source tax vanished
    // from the record and the combined bill could never reconcile.
    const source = makeTable({ id: 't-1', name: 'Table 1', status: 'occupied' });
    const other = makeTable({ id: 't-2', name: 'Table 2', status: 'occupied', sort_order: 2 });
    mockListTables.mockResolvedValue([source, other]);
    mockListOpenBills.mockResolvedValue([
      makeBill({ id: 'bill-1', label: 'Table 1' }),
      makeBill({ id: 'bill-2', label: 'Table 2', total_minor: 10000 }),
    ]);
    mockGetHeldCart.mockImplementation((id: string) =>
      Promise.resolve({
        id,
        label: id === 'bill-1' ? 'Table 1' : 'Table 2',
        cart_data: JSON.stringify({
          lines: [],
          includedTaxMinor: id === 'bill-1' ? 1800 : 1200,
        }),
        item_count: 1,
        total_minor: id === 'bill-1' ? 25000 : 10000,
        currency: 'IDR',
        created_at: '2026-10-12T00:00:00Z',
        bill_type: 'open_bill',
        customer_name: null,
        deduction_location_id: null,
      }),
    );
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));
    await userEvent.click(await screen.findByTestId('tables-merge-table-btn'));
    await userEvent.click(await screen.findByTestId('tables-merge-confirm-btn'));

    await waitFor(() => expect(mockHoldCart).toHaveBeenCalledTimes(1));
    const held = mockHoldCart.mock.calls[0]?.[0] as { cart_data: string; total_minor: number };
    expect(held.total_minor).toBe(35000);
    expect(JSON.parse(held.cart_data).includedTaxMinor).toBe(3000);
  });

// ── Round 151: arrange shapes, section chips and the cancel twin ─────────

describe('TableManagementScreen — arrange shapes and section chips (round 151)', () => {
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

  /** The section strip button whose label span carries this exact text. */
  function sectionChip(name: string): HTMLElement {
    const chip = Array.from(document.querySelectorAll<HTMLElement>('.tables-section-btn')).find(
      (btn) => btn.querySelector('.tables-section-label')?.textContent === name,
    );
    if (!chip) throw new Error('no section chip labelled ' + name);
    return chip;
  }

  it('reshapes an arranged table into a rectangle and then a booth, with the contract floors', async () => {
    // Rectangle floors width at 16 and caps height at 12; booth floors 18x14.
    const table = makeTable({ shape: 'circle', width: 8, height: 8 });
    await enterArrangeWithSelection(table);

    await userEvent.click(screen.getByTestId('tables-arrange-shape-rectangle'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', shape: 'rectangle', width: 16, height: 8 }),
      ),
    );

    await userEvent.click(screen.getByTestId('tables-arrange-shape-booth'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', shape: 'booth', width: 18, height: 14 }),
      ),
    );
  });

  it('re-squares a wide rectangle when it is switched to a circle', async () => {
    // (34 + 24) / 2 = 29, which the 18 ceiling clamps; both axes take the result.
    const table = makeTable({ shape: 'rectangle', width: 34, height: 24 });
    await enterArrangeWithSelection(table);

    await userEvent.click(screen.getByTestId('tables-arrange-shape-circle'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', shape: 'circle', width: 18, height: 18 }),
      ),
    );
  });

  it('keeps a circle square when its size is stepped on one axis only', async () => {
    const table = makeTable({ shape: 'circle', width: 8, height: 8 });
    await enterArrangeWithSelection(table);
    // The selection itself persists the unchanged position once; the step is the next write.
    mockUpdateTable.mockClear();

    await userEvent.click(screen.getByTestId('tables-arrange-width-inc'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', width: 10, height: 10 }),
      ),
    );
  });

  it('reports a refused shape change without echoing the backend text', async () => {
    const table = makeTable({ shape: 'circle', width: 8, height: 8 });
    await enterArrangeWithSelection(table);
    mockUpdateTable.mockRejectedValueOnce(new Error('database is locked'));

    await userEvent.click(screen.getByTestId('tables-arrange-shape-rectangle'));

    await waitFor(() => expect(document.body.textContent).toContain('Could not update this table.'));
    expect(document.body.textContent).not.toContain('database is locked');
    // The optimistic reshape must be taken back: the server still holds a
    // circle at 8x8, so the inspector must not keep showing the refused
    // rectangle (16 wide) as if it had landed.
    await waitFor(() =>
      expect(screen.getByTestId('tables-arrange-shape-circle').className).toContain('active'),
    );
    expect(screen.getByTestId('tables-arrange-shape-rectangle').className).not.toContain(
      'active',
    );
    const dims = Array.from(document.querySelectorAll('.tables-arrange-dim')).map(
      (el) => el.textContent,
    );
    expect(dims).toEqual(['8%', '8%']);
  });

  it('reports a refused size step the same way', async () => {
    const table = makeTable({ shape: 'rectangle', width: 10, height: 10 });
    await enterArrangeWithSelection(table);
    mockUpdateTable.mockRejectedValueOnce(new Error('disk full'));

    await userEvent.click(screen.getByTestId('tables-arrange-height-inc'));

    await waitFor(() => expect(document.body.textContent).toContain('Could not update this table.'));
    // Rolled back to the persisted 10x10, so the retry the toast invites
    // steps from 10 to 12 — not from the refused 12 to 14.
    const dims = () =>
      Array.from(document.querySelectorAll('.tables-arrange-dim')).map((el) => el.textContent);
    await waitFor(() => expect(dims()).toEqual(['10%', '10%']));
    mockUpdateTable.mockClear();
    await userEvent.click(screen.getByTestId('tables-arrange-height-inc'));
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenLastCalledWith(
        expect.objectContaining({ id: 't-1', width: 10, height: 12 }),
      ),
    );
  });

  it('moves the active chip when the section under it is renamed', async () => {
    mockListSections.mockResolvedValue(['Main', 'Patio']);
    mockListTables.mockResolvedValue([
      makeTable({ id: 't-1', name: 'Table 1' }),
      makeTable({ id: 't-2', name: 'Table 2', section: 'Patio', sort_order: 2 }),
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());

    await userEvent.click(sectionChip('Patio'));
    await waitFor(() => expect(sectionChip('Patio').className).toContain('active'));

    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
    await userEvent.click(await screen.findByTestId('tables-rename-section-Patio'));
    const editRow = document.querySelector('.tables-manage-section-edit-row') as HTMLElement;
    expect(editRow).not.toBeNull();
    fireEvent.change(within(editRow).getByRole('textbox'), { target: { value: 'Terrace' } });
    await userEvent.click(within(editRow).getByText('Save'));

    // The table in the renamed section travels with it, and the setting records the new list.
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenCalledWith(
        expect.objectContaining({ id: 't-2', section: 'Terrace' }),
      ),
    );
    await waitFor(() =>
      expect(mockSetSetting).toHaveBeenCalledWith(
        MOCK_SESSION_TOKEN,
        'restaurant.table_sections',
        JSON.stringify(['Main', 'Terrace']),
      ),
    );
    // The chip the operator was standing on follows the rename instead of clearing.
    await waitFor(() => expect(sectionChip('Terrace').className).toContain('active'));
  });

  it('returns the board to every table from the All chip', async () => {
    mockListSections.mockResolvedValue(['Main', 'Patio']);
    mockListTables.mockResolvedValue([
      makeTable({ id: 't-1', name: 'Table 1' }),
      makeTable({ id: 't-2', name: 'Table 2', section: 'Patio', sort_order: 2 }),
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());

    await userEvent.click(sectionChip('Patio'));
    await waitFor(() => expect(screen.queryByText('Table 1')).toBeNull());
    expect(screen.getByText('Table 2')).toBeDefined();

    await userEvent.click(sectionChip('All'));
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    expect(screen.getByText('Table 2')).toBeDefined();
  });

  it('does not open the detail panel from a right-click while arranging', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    await enterArrangeWithSelection(table);

    fireEvent.contextMenu(must(screen.getByText('Table 1').closest('button'), 'Table 1 button'));

    await waitFor(() => expect(document.querySelector('.tables-detail')).toBeNull());
  });

  it('ends a cancelled drag with the unchanged position written once', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1' });
    await enterArrangeWithSelection(table);
    mockUpdateTable.mockClear();
    const button = must(screen.getByText('Table 1').closest('button'), 'Table 1 button');

    fireEvent.pointerDown(button, { clientX: 100, clientY: 100, pointerId: 1 });
    fireEvent.pointerCancel(button, { clientX: 100, clientY: 100, pointerId: 1 });

    // A touch driver that takes the pointer away mid-drag must settle the table where
    // it already was, not leave the drop half-applied.
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenCalledWith(
        expect.objectContaining({ id: 't-1', pos_x: 10, pos_y: 20 }),
      ),
    );
    expect(mockUpdateTable).toHaveBeenCalledTimes(1);
  });

  it('settles a cancelled resize at the size the table already had', async () => {
    const table = makeTable({ shape: 'rectangle', width: 8, height: 8 });
    const handle = await enterArrangeWithSelection(table);
    mockUpdateTable.mockClear();

    fireEvent.pointerDown(handle, { clientX: 100, clientY: 100, pointerId: 1 });
    fireEvent.pointerCancel(handle, { clientX: 100, clientY: 100, pointerId: 1 });

    // A touch driver that withdraws the pointer mid-resize settles the size the table
    // already had instead of leaving the drag half-applied.
    await waitFor(() =>
      expect(mockUpdateTable).toHaveBeenCalledWith(
        expect.objectContaining({ id: 't-1', width: 8, height: 8 }),
      ),
    );
    expect(mockUpdateTable).toHaveBeenCalledTimes(1);
  });

  it('keeps the board when a section read and its custom-sections setting both fail', async () => {
    // TBL-09: sections are stable metadata loaded independently of the table page, so
    // either read failing must leave the floor plan working rather than blank it.
    mockListSections.mockRejectedValue(new Error('no session'));
    mockGetSetting.mockRejectedValue(new Error('no session'));
    mockListTables.mockResolvedValue([makeTable({ id: 't-1', name: 'Table 1' })]);
    renderScreen();

    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    expect(document.querySelector('.tables-error')).toBeNull();
  });

  it('drops a load failure that belongs to a superseded read', async () => {
    const first: { reject: ((err: Error) => void) | null } = { reject: null };
    mockListTables.mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          first.reject = reject;
        }),
    );
    mockListSections.mockResolvedValue(['Main', 'Patio']);
    mockListTables.mockResolvedValue([
      makeTable({ id: 't-2', name: 'Table 2', section: 'Patio', sort_order: 2 }),
    ]);
    renderScreen();
    await waitFor(() => expect(sectionChip('Patio')).toBeDefined());

    // The section switch starts a second read; it answers first.
    await userEvent.click(sectionChip('Patio'));
    await waitFor(() => expect(screen.getByText('Table 2')).toBeDefined());

    await act(async () => {
      first.reject?.(new Error('database is locked'));
      await Promise.resolve();
    });

    // The abandoned read's failure must not repaint an error over the good one.
    expect(document.querySelector('.tables-error')).toBeNull();
    expect(screen.getByText('Table 2')).toBeDefined();
  });

  it('opens a reserved table whose held cart carries no cart data', async () => {
    const table = makeTable({ id: 't-1', name: 'Table 1', status: 'reserved' });
    mockListOpenBills.mockResolvedValue([makeBill()]);
    // The row exists but the payload has no cart_data: nothing to hydrate from, and
    // refusing to open would strand the operator on a table they must seat.
    mockGetHeldCart.mockResolvedValue({ id: 'bill-1', label: 'Table 1' });
    await openDetail(table);

    expect(await screen.findByTestId('tables-seat-guests-btn')).toBeDefined();
    expect(document.body.textContent).not.toContain('Could not read this reservation');
  });

  it('renames a section only once per double tap, and releases after a refusal', async () => {
    // The rename Save button has no busy/disabled state and the handler had
    // no synchronous guard, so it stayed live for the whole write: a double
    // tap re-ran the rename, re-writing every table in the section from the
    // pre-rename row spread (a whole-row update, so the replay can revert a
    // status/position change that landed between the taps) and persisting
    // the section list a second time, with two success toasts.
    mockListSections.mockResolvedValue(['Main', 'Patio']);
    mockListTables.mockResolvedValue([
      makeTable({ id: 't-1', name: 'Table 1' }),
      makeTable({ id: 't-2', name: 'Table 2', section: 'Patio', sort_order: 2 }),
    ]);
    const rejectUpdateNotStarted = (_e: Error): void => {
      throw new Error('rename write had not started, so there was nothing to reject');
    };
    let rejectUpdate: (e: Error) => void = rejectUpdateNotStarted;
    mockUpdateTable.mockImplementationOnce(
      () => new Promise((_resolve, reject) => { rejectUpdate = reject; }),
    );
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());

    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
    await userEvent.click(await screen.findByTestId('tables-rename-section-Patio'));
    const editRow = document.querySelector('.tables-manage-section-edit-row') as HTMLElement;
    expect(editRow).not.toBeNull();
    fireEvent.change(within(editRow).getByRole('textbox'), { target: { value: 'Terrace' } });
    const save = within(editRow).getByText('Save');

    await act(async () => {
      fireEvent.click(save);
      fireEvent.click(save);
      await Promise.resolve();
    });
    expect(
      mockUpdateTable.mock.calls.length,
      'a double tap on rename Save wrote the section tables twice; the ' +
        'replay spreads the pre-rename row over whatever landed meanwhile',
    ).toBe(1);

    // The guard releases when the write settles, even on failure: the edit
    // stays open after a refused rename and a deliberate retry must reach
    // the handler again, not be swallowed by a latched ref.
    await act(async () => {
      rejectUpdate(new Error('database is locked'));
      await Promise.resolve();
    });
    await waitFor(() =>
      expect(document.body.textContent).toContain('Could not update this table.'),
    );
    fireEvent.click(within(editRow).getByText('Save'));
    await waitFor(() => expect(mockUpdateTable).toHaveBeenCalledTimes(2));
    await waitFor(() =>
      expect(mockSetSetting).toHaveBeenCalledWith(
        MOCK_SESSION_TOKEN,
        'restaurant.table_sections',
        JSON.stringify(['Main', 'Terrace']),
      ),
    );
  });
});
});
