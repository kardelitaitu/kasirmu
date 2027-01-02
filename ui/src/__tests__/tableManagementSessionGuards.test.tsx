import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, screen, waitFor, fireEvent, within } from '@testing-library/react';
import { render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import TableManagementScreen from '@/features/tables/TableManagementScreen';
import { ToastProvider } from '@/components/Toast';
import tablesFtl from '@/locales/tables.ftl?raw';
import type { Table } from '@/api/tables';
import type * as SalesApi from '@/api/sales';
import { resetMemoryLeasesForTest } from '@/features/sales/hooks/useTabLeases';

/**
 * Table Management — the session guards and section writers (round 120).
 *
 * ui/src/test-setup.ts installs a GLOBAL mock of '@/contexts/WorkspaceContext'
 * whose useWorkspace answers one constant token and IGNORES every provider value
 * (see its comment: custom values must be overridden per test). Every
 * `if (!sessionToken) return;` guard in the screen was therefore unreachable by
 * construction from the two sibling suites. This file overrides the module with a
 * token held in a store read through useSyncExternalStore, so a case can LAPSE
 * the session mid-life: the table list survives a lapse (loadTables returns early
 * without clearing), so a tap still reaches each handler's own guard.
 */

const tokenStore = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  let state: string | null = 'tok-1';
  return {
    get: () => state,
    set: (next: string | null) => {
      state = next;
      for (const l of listeners) l();
    },
    subscribe: (l: () => void) => {
      listeners.add(l);
      return () => {
        listeners.delete(l);
      };
    },
    reset: () => {
      state = 'tok-1';
    },
  };
});

const {
  mockListTables,
  mockListSections,
  mockCreateTable,
  mockDeleteTable,
  mockListOpenBills,
  mockGetHeldCart,
  mockHoldCart,
  mockDeleteHeldCart,
  mockPrintSalesReceipt,
  mockGetSetting,
  mockSetSetting,
} = vi.hoisted(() => ({
  mockListTables: vi.fn(),
  mockListSections: vi.fn(),
  mockCreateTable: vi.fn(),
  mockDeleteTable: vi.fn(),
  mockListOpenBills: vi.fn(),
  mockGetHeldCart: vi.fn(),
  mockHoldCart: vi.fn(),
  mockDeleteHeldCart: vi.fn(),
  mockPrintSalesReceipt: vi.fn(),
  mockGetSetting: vi.fn(),
  mockSetSetting: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  const { useSyncExternalStore } = await import('react');
  const base = {
    activeWorkspace: null,
    setActiveWorkspace: () => {},
    activeInstance: null,
    setActiveInstance: () => {},
    availableWorkspaces: [],
    workspaceScreens: [],
    loading: false,
    error: null,
    retry: () => {},
    lastWorkspace: null,
    switchStore: () => {},
    resolvedStoreId: 'default',
    swapSessionToken: () => Promise.resolve(),
    terminalId: '',
  };
  return {
    ...actual,
    useWorkspace: () => {
      const sessionToken = useSyncExternalStore(tokenStore.subscribe, tokenStore.get, tokenStore.get);
      return { ...base, sessionToken };
    },
    useWorkspaceScope: () => ({ storeId: 'default', instanceId: 'default', typeKey: 'default' }),
  };
});

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<typeof SalesApi>();
  return {
    ...actual,
    listOpenBillsScoped: () => mockListOpenBills(),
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
  listSectionsScoped: () => mockListSections(),
  updateTableStatus: (_t: string, id: string, status: string) => Promise.resolve({ id, status }),
  updateTableStatusScoped: (_t: string, id: string, status: string) => Promise.resolve({ id, status }),
  releaseTable: () => Promise.resolve(undefined),
  releaseTableScoped: () => Promise.resolve(undefined),
  createTable: (_token: string, table: Table) => mockCreateTable(table),
  createTableScoped: (_token: string, table: Table) => mockCreateTable(table),
  updateTable: (_token: string, table: Table) => Promise.resolve(table),
  updateTableScoped: (_token: string, table: Table) => Promise.resolve(table),
  deleteTable: (_token: string, id: string) => mockDeleteTable(id),
  deleteTableScoped: (_token: string, id: string) => mockDeleteTable(id),
}));

vi.mock('@/api/settings', () => ({
  getSettingScoped: (...args: unknown[]) => mockGetSetting(...args),
  setSettingScoped: (...args: unknown[]) => mockSetSetting(...args),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: () => Promise.resolve(() => {}),
  once: () => Promise.resolve(() => {}),
  emit: () => Promise.resolve(),
  unlisten: () => Promise.resolve(),
}));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(tablesFtl));
const l10n = new ReactLocalization([bundle]);

function renderScreen() {
  return render(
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

/** Lapse the session after the first load has landed. */
async function lapseSession() {
  await act(async () => {
    tokenStore.set(null);
  });
}

function toastText(): string {
  return document.querySelector('.toast__message')?.textContent ?? '';
}

describe('TableManagementScreen — session guards and section writers', () => {
  beforeEach(() => {
    resetMemoryLeasesForTest();
    tokenStore.reset();
    for (const fn of [
      mockListTables,
      mockListSections,
      mockCreateTable,
      mockDeleteTable,
      mockListOpenBills,
      mockGetHeldCart,
      mockHoldCart,
      mockDeleteHeldCart,
      mockPrintSalesReceipt,
      mockGetSetting,
      mockSetSetting,
    ]) {
      fn.mockReset();
    }
    mockListTables.mockResolvedValue([makeTable()]);
    mockListSections.mockResolvedValue([]);
    mockCreateTable.mockResolvedValue(undefined);
    mockDeleteTable.mockResolvedValue(undefined);
    mockListOpenBills.mockResolvedValue([]);
    mockGetHeldCart.mockResolvedValue(null);
    mockHoldCart.mockResolvedValue({ id: 'held-1' });
    mockDeleteHeldCart.mockResolvedValue(undefined);
    mockPrintSalesReceipt.mockResolvedValue({ printed: true });
    mockGetSetting.mockResolvedValue(null);
    mockSetSetting.mockResolvedValue(undefined);
  });

  it('refuses to add a table once the session has lapsed', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByTestId('tables-add-table-btn'));
    fireEvent.change(await screen.findByLabelText(/name/i), { target: { value: 'Table 9' } });
    await lapseSession();
    fireEvent.click(screen.getByRole('button', { name: 'Save Table' }));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockCreateTable).not.toHaveBeenCalled();
  });

  it('refuses to delete a table once the session has lapsed', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);
    await userEvent.click(await screen.findByTestId('tables-delete-table-btn'));
    await lapseSession();
    // This confirm is the INLINE banner inside the detail panel, not the shared
    // ConfirmDialog: its footer carries plain Delete / Cancel buttons.
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockDeleteTable).not.toHaveBeenCalled();
  });

  it('refuses a reservation once the session has lapsed', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);
    await userEvent.click(await screen.findByTestId('tables-open-reserve-btn'));
    fireEvent.change(await screen.findByLabelText(/guest name/i), { target: { value: 'Ana' } });
    await lapseSession();
    fireEvent.click(screen.getByTestId('tables-reserve-confirm-btn'));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockHoldCart).not.toHaveBeenCalled();
  });

  it('refuses to add a section once the session has lapsed', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
    fireEvent.change(await screen.findByTestId('tables-new-section-input'), {
      target: { value: 'Patio' },
    });
    await lapseSession();
    fireEvent.click(screen.getByTestId('tables-add-section-btn'));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockSetSetting).not.toHaveBeenCalled();
  });

  it('refuses to rename a section once the session has lapsed', async () => {
    mockListSections.mockResolvedValue(['Teras']);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
    await userEvent.click(await screen.findByTestId('tables-rename-section-Teras'));
    const row = document.querySelector('[data-testid="tables-manage-section-Teras"]') as HTMLElement;
    fireEvent.change(within(row).getByRole('textbox'), { target: { value: 'Teras Bar' } });
    await lapseSession();
    fireEvent.click(within(row).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockSetSetting).not.toHaveBeenCalled();
  });

  it('refuses to delete a section once the session has lapsed', async () => {
    mockListSections.mockResolvedValue(['Teras']);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByTestId('tables-manage-sections-btn'));
    await userEvent.click(await screen.findByTestId('tables-delete-section-Teras'));
    await lapseSession();
    fireEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockSetSetting).not.toHaveBeenCalled();
  });

  it('refuses a table move once the session has lapsed', async () => {
    mockListTables.mockResolvedValue([
      makeTable({ status: 'occupied', name: 'Table 1' }),
      makeTable({ id: 't-2', name: 'Table 2', status: 'available' }),
    ]);
    mockListOpenBills.mockResolvedValue([
      { id: 'bill-1', label: 'Table 1', item_count: 1, total_minor: 25000, currency: 'IDR', created_at: '', bill_type: 'open_bill', customer_name: null },
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);
    await userEvent.click(await screen.findByTestId('tables-move-table-btn'));
    await lapseSession();
    fireEvent.click(await screen.findByTestId('tables-move-confirm-btn'));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockHoldCart).not.toHaveBeenCalled();
  });

  it('refuses a table merge once the session has lapsed', async () => {
    mockListTables.mockResolvedValue([
      makeTable({ status: 'occupied', name: 'Table 1' }),
      makeTable({ id: 't-2', name: 'Table 2', status: 'occupied' }),
    ]);
    mockListOpenBills.mockResolvedValue([
      { id: 'bill-1', label: 'Table 1', item_count: 1, total_minor: 25000, currency: 'IDR', created_at: '', bill_type: 'open_bill', customer_name: null },
      { id: 'bill-2', label: 'Table 2', item_count: 2, total_minor: 50000, currency: 'IDR', created_at: '', bill_type: 'open_bill', customer_name: null },
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Table 1')).toBeDefined());
    await userEvent.click(screen.getByText('Table 1').closest('button')!);
    await userEvent.click(await screen.findByTestId('tables-merge-table-btn'));
    await lapseSession();
    fireEvent.click(await screen.findByTestId('tables-merge-confirm-btn'));
    await waitFor(() => expect(toastText()).toMatch(/sign in|pos-toast-auth-required/i));
    expect(mockDeleteHeldCart).not.toHaveBeenCalled();
  });
});
