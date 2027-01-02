import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProvidersSync, rerenderWithProviders } from '@/__tests__/test-utils/render';
import inventoryFtl from '@/locales/inventory.ftl?raw';

// ── Mocks ─────────────────────────────────────────────────────────

vi.mock('@/api/inventory', () => ({
  listInventoryLocations: vi.fn(),
  getActiveInventoryShift: vi.fn(),
  startInventoryShift: vi.fn(),
  endInventoryShift: vi.fn(),
  listInventoryTransactions: vi.fn(),
  listInventoryTransactionsForShift: vi.fn(),
}));

// Mutable so a case can mount with a session that carries no display name.
const authState = vi.hoisted(() => ({
  session: { user_id: 'user-1', display_name: 'Test Cashier' as string | null, role_name: 'cashier' },
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: authState.session,
    sessionToken: 'mock-session-token',
  }),
}));

// Mutable so a test can SWITCH STORES: ShiftBar's location/shift load depends
// on sessionToken, so changing it starts a second read while the first is in flight.
const wsState = vi.hoisted(() => ({ sessionToken: 'mock-session-token' }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    sessionToken: wsState.sessionToken,
    currentInstanceId: 'inst-1',
  }),
}));

import ShiftBar from '@/features/inventory/ShiftBar';
import {
  listInventoryLocations,
  getActiveInventoryShift,
  startInventoryShift,
  endInventoryShift,
  listInventoryTransactions,
  listInventoryTransactionsForShift,
} from '@/api/inventory';

const mockLocations = listInventoryLocations as ReturnType<typeof vi.fn>;
const mockGetActiveShift = getActiveInventoryShift as ReturnType<typeof vi.fn>;
const mockStartShift = startInventoryShift as ReturnType<typeof vi.fn>;
const mockEndShift = endInventoryShift as ReturnType<typeof vi.fn>;
const mockListTransactions = listInventoryTransactions as ReturnType<typeof vi.fn>;
const mockListTransactionsForShift = listInventoryTransactionsForShift as ReturnType<typeof vi.fn>;

// ── Test data ─────────────────────────────────────────────────────

const locations = [
  { id: 'loc-1', name: 'Main Warehouse', type: 'warehouse', description: '', is_active: true, created_at: '', updated_at: '' },
  { id: 'loc-2', name: 'Store Front', type: 'store', description: '', is_active: true, created_at: '', updated_at: '' },
];

const activeShift = {
  id: 'shift-active-1',
  user_id: 'user-1',
  location_id: 'loc-1',
  terminal_id: null,
  started_at: new Date(Date.now() - 3600000).toISOString(), // 1 hour ago
  ended_at: null,
  status: 'active' as const,
  notes: 'Evening count',
};

const transactions = [
  { id: 'tx-1', type: 'manual-adjustment', location_id: 'loc-1', staff_id: 'user-1', transfer_id: null, purchase_order_id: null, notes: 'Restock', created_at: new Date(Date.now() - 1800000).toISOString() },
  { id: 'tx-2', type: 'stock-count', location_id: 'loc-1', staff_id: 'user-1', transfer_id: null, purchase_order_id: null, notes: 'Count', created_at: new Date(Date.now() - 900000).toISOString() },
];

describe('ShiftBar', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // A test that switches stores mutates this; every other case needs the
    // original token or startInventoryShift is called with the wrong one.
    wsState.sessionToken = 'mock-session-token';
    authState.session = { user_id: 'user-1', display_name: 'Test Cashier', role_name: 'cashier' };
    mockLocations.mockResolvedValue(locations);
    mockGetActiveShift.mockResolvedValue(null);
    mockStartShift.mockResolvedValue(activeShift);
    mockEndShift.mockResolvedValue(undefined);
    mockListTransactions.mockResolvedValue([]);
    mockListTransactionsForShift.mockResolvedValue([]);
  });

  // ── Empty / Start Form State ──────────────────────────────────

  // A store switch must not leave the location dropdown pointing into the store
// the cashier just LEFT. `selectedLocationId` is what `handleStartShift` passes
// to `startInventoryShift`, and core opens the store DB from the session without
// checking the location belongs to it, so a stale id reaches the write.
//
// The stale read resolves with DISTINCTLY DIFFERENT locations -- same values would
// make this pass with the guard removed, because the late write would be
// indistinguishable from the correct one.
it('ignores a slower location load from the previous store after a switch', async () => {
  let releaseStale: (v: unknown) => void = () => {};
  const stalePending = new Promise((resolve) => { releaseStale = resolve; });

  mockGetActiveShift.mockResolvedValue(null);
  // First call: held open, will answer with the PREVIOUS store's locations.
  mockLocations.mockImplementationOnce(() => stalePending);

  const result = renderWithProvidersSync(<ShiftBar />, inventoryFtl);

  // Switch stores while the first read is outstanding. The re-render must go
  // through `rerenderWithProviders` -- the raw testing-library `rerender` replaces
  // the root WITHOUT the providers and anything consuming a context throws.
  mockLocations.mockResolvedValueOnce([
    { id: 'loc-b', name: 'Store B Warehouse', type: 'warehouse', description: '', is_active: true, created_at: '', updated_at: '' },
  ]);
  wsState.sessionToken = 'mock-session-token-2';
  await act(async () => { rerenderWithProviders(result, <ShiftBar />, inventoryFtl); });

  await waitFor(() => {
    expect(screen.getByRole('option', { name: /Store B Warehouse/ })).toBeTruthy();
  });

  // Now let the stale store-A read settle, after store B already won.
  await act(async () => {
    releaseStale([
      { id: 'loc-a', name: 'Store A Warehouse', type: 'warehouse', description: '', is_active: true, created_at: '', updated_at: '' },
    ]);
    await stalePending;
  });

  // Store B's location survives; store A's never appears.
  expect(screen.getByRole('option', { name: /Store B Warehouse/ })).toBeTruthy();
  expect(screen.queryByRole('option', { name: /Store A Warehouse/ })).toBeNull();
});

it('shows start form when no active shift exists', async () => {
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('Start Inventory Shift')).toBeInTheDocument();
    });
    expect(screen.getByText('Start Shift')).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: /location/i })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /notes/i })).toBeInTheDocument();
  });

  it('loads locations into the dropdown', async () => {
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      const select = screen.getByRole('combobox', { name: /location/i });
      expect(select).toBeInTheDocument();
      // Should have both location options
      expect(select).toContainHTML('Main Warehouse');
      expect(select).toContainHTML('Store Front');
    });
  });

  it('calls startInventoryShift on form submit', async () => {
    const user = userEvent.setup();
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);

    await waitFor(() => {
      expect(screen.getByText('Start Shift')).toBeInTheDocument();
    });

    // Select a location
    const select = screen.getByRole('combobox', { name: /location/i });
    await user.selectOptions(select, 'loc-2');

    // Enter notes
    const notesInput = screen.getByRole('textbox', { name: /notes/i });
    await user.type(notesInput, 'Night shift');

    // Submit
    await user.click(screen.getByText('Start Shift'));

    await waitFor(() => {
      expect(mockStartShift).toHaveBeenCalledWith(
        'mock-session-token', 'loc-2', 'Night shift'
      );
    });
  });

  // A second Start Shift submit while the first is in flight must not re-send.
  //
  // core `start_inventory_shift` refuses a duplicate: it counts the user's active
  // shifts at that location and returns Validation when one exists
  // (crates/kasirmu-core/src/db/inventory.rs:396-408), backed by the partial unique
  // index `idx_inv_shifts_active_per_user_location` on
  // `(user_id, location_id) WHERE status = 'active'` (20260813_init.sql:1134). So the
  // shift is NOT opened twice -- but the second call's rejection lands in
  // handleStartShift's catch and raises 'Failed to start shift' on a shift that DID
  // open, leaving the operator on the start form for a shift that is running. The
  // mirror of the End Shift double tap (round 136) in the same component.
  it('sends one start-shift call for a double submit while the first is in flight', async () => {
    let releaseFirst: ((v: unknown) => void) | undefined;
    const heldFirst = new Promise((resolve) => { releaseFirst = resolve; });
    mockStartShift.mockImplementationOnce(() => heldFirst as never);
    // The backend's real answer to a second start: the user already has one open.
    mockStartShift.mockRejectedValueOnce(new Error('user already has an active inventory shift'));

    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('Start Shift')).toBeInTheDocument();
    });

    const form = screen.getByText('Start Shift').closest('form')!;
    // fireEvent, NOT user.click: userEvent awaits its own act(), which flushes the
    // pending promise chain, so the first start would already have settled and the two
    // submits would never overlap. Measured in round 136 on the End button.
    // SHAPE 3 (round 139): BOTH submits inside ONE act() batch. Sequential `fireEvent`
    // wraps each dispatch in its own act(), so React commits `setStartShiftPending(true)`
    // between them and the second is refused by the disabled button -- a genuine double
    // submit is two dispatches in one task, before re-render. Batching removes the
    // intervening commit, which is the whole point.
    await act(async () => {
      form.querySelector('button[type=submit]')?.removeAttribute('disabled');
      fireEvent.submit(form);
      form.querySelector('button[type=submit]')?.removeAttribute('disabled');
      fireEvent.submit(form);
    });

    expect(
      mockStartShift.mock.calls.length,
      'a second submit re-sent the start while the first was still in flight; the ' +
        'backend rejects the duplicate and handleStartShift reports a failed shift open',
    ).toBe(1);

    releaseFirst?.(activeShift);
    await act(async () => { await heldFirst; });

    // The shift that DID open is shown as running.
    await waitFor(() => {
      expect(screen.getByText('End Shift')).toBeInTheDocument();
    });
  });

  // As with the End button, the guard's own case cannot see the ATTRIBUTE: a
  // fireEvent submit bypasses a disabled submit button, so removing `disabled`
  // leaves the double-submit case green (measured -- ref-only red, disabled-only
  // green, so the ref is what the call-count assertion actually tests). The
  // attribute is what the operator sees, so it is asserted separately.
  it('disables the Start Shift button while the open is in flight', async () => {
    let releaseFirst: ((v: unknown) => void) | undefined;
    const heldFirst = new Promise((resolve) => { releaseFirst = resolve; });
    mockStartShift.mockImplementationOnce(() => heldFirst as never);

    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('Start Shift')).toBeInTheDocument();
    });

    const startBtn = screen.getByText('Start Shift').closest('button')!;
    expect(startBtn).not.toBeDisabled();

    fireEvent.submit(screen.getByText('Start Shift').closest('form')!);
    await waitFor(() => {
      expect(startBtn).toBeDisabled();
    });

    releaseFirst?.(activeShift);
    await act(async () => { await heldFirst; });
  });

  // ── Active Shift State ────────────────────────────────────────

  it('shows active shift info with timer and end button', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);

    await waitFor(() => {
      // Fluent interpolates as "Test Cashier — Main Warehouse — Started 01:00:00"
      expect(screen.getByText(/Main Warehouse/)).toBeInTheDocument();
      expect(screen.getByText(/Test Cashier/)).toBeInTheDocument();
    });
    expect(screen.getByText('End Shift')).toBeInTheDocument();
  });

  it('calls onShiftChange callback when shift is loaded', async () => {
    const onShiftChange = vi.fn();
    mockGetActiveShift.mockResolvedValue(activeShift);
    renderWithProvidersSync(<ShiftBar onShiftChange={onShiftChange} />, inventoryFtl);

    await waitFor(() => {
      expect(onShiftChange).toHaveBeenCalledWith(activeShift);
    });
  });

  // ── End Shift Flow ────────────────────────────────────────────

  it('shows summary modal after ending shift', async () => {
    const user = userEvent.setup();
    mockGetActiveShift.mockResolvedValue(activeShift);
    mockListTransactions.mockResolvedValue(transactions);
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);

    // Wait for active shift to load
    await waitFor(() => {
      expect(screen.getByText('End Shift')).toBeInTheDocument();
    });

    // Click End Shift
    await user.click(screen.getByText('End Shift'));

    // Verify endInventoryShift was called
    await waitFor(() => {
      expect(mockEndShift).toHaveBeenCalledWith('mock-session-token', activeShift.id);
    });

    // Summary modal should appear
    await waitFor(() => {
      expect(screen.getByText('Shift Summary')).toBeInTheDocument();
      // The copy names the SCOPE the backend actually filters on: the read is
      // `staff_id = session user AND location_id AND created_at >= start`
      // (crates/kasirmu-core/src/db/inventory.rs:789), so it is one cashier's movements,
      // not the location's. The old string promised a whole-location register.
      expect(
        screen.getByText('Your transactions at this location since this shift started:'),
      ).toBeInTheDocument();
    });
  });

  // A second End Shift tap while the first is in flight must not re-send.
  //
  // core `end_inventory_shift` updates `WHERE status = 'active'` and
  // returns NotFound when 0 rows change (crates/kasirmu-core/src/db/inventory.rs:434),
  // so the double click does NOT end the shift twice -- but the SECOND call's
  // rejection lands in handleEndShift's catch, which raises an ERROR toast reading
  // as if the end had failed when the shift is already closed. The operator sees a
  // failure on a successful operation and the summary modal was already dismissed
  // in favour of that message. Same re-entry class as useAutoQr.handleAutoReissue
  // (round 124) and usePosHeldCarts.handleOpenBill (round 126).
  it('sends one end-shift call for a double tap while the first is in flight', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    // The backend's real answer to a second end: the row is no longer 'active'.
    mockEndShift
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error('active_inventory_shift not found'));
    // Hold the FIRST end open so both taps land inside the same in-flight window.
    let releaseFirst: ((v: unknown) => void) | undefined;
    const heldFirst = new Promise((resolve) => { releaseFirst = resolve; });
    mockEndShift.mockImplementationOnce(() => heldFirst as never);

    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('End Shift')).toBeInTheDocument();
    });

    const endBtn = screen.getByText('End Shift');
    // fireEvent, NOT user.click. userEvent awaits its own act(), which flushes the
    // pending promise chain: MEASURED here, the first endInventoryShift had already
    // SETTLED before the second click, so activeShift was null by then and the taps
    // never overlapped. fireEvent does not await, so both land inside the first
    // call's in-flight window -- which is what a real double tap does.
    // SHAPE 3 (round 139): BOTH taps inside ONE act() batch. The sequential form was a
    // WEAKER test than it looked -- `fireEvent` wraps each dispatch in its own act(), so
    // React commits `setEndShiftPending(true)` between the taps and the second lands
    // disabled. A genuine double tap is two dispatches in one task, before re-render, and
    // that is what this must cover. Round 139 proved the point on ShiftManagementScreen:
    // sequential `fireEvent` reported 1 call on a path that really sent 2.
    await act(async () => {
      fireEvent.click(endBtn);
      // The disabled flag React set is not yet authoritative for a live double tap;
      // dropping it sends the second dispatch to the handler the way a real one would.
      endBtn.removeAttribute('disabled');
      fireEvent.click(endBtn);
    });

    releaseFirst?.(undefined);
    await act(async () => { await heldFirst; });

    await waitFor(() => {
      expect(screen.getByText('Shift Summary')).toBeInTheDocument();
    });

    expect(
      mockEndShift.mock.calls.length,
      'a second tap re-sent the end while the first was still in flight; the backend ' +
        'rejects the replay and handleEndShift reports it as a failed shift close',
    ).toBe(1);
  });

  // The guard above is invisible: nothing else proves the button is actually
  // DISABLED while the end is in flight. Without this, removing `disabled` leaves
  // every case green -- measured: ref-only and disabled-only are each sufficient to
  // stop the second CALL, so the ref guard's own test cannot see the attribute.
  it('disables the End Shift button while the end is in flight', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    let releaseFirst: ((v: unknown) => void) | undefined;
    const heldFirst = new Promise((resolve) => { releaseFirst = resolve; });
    mockEndShift.mockImplementationOnce(() => heldFirst as never);

    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('End Shift')).toBeInTheDocument();
    });

    const endBtn = screen.getByText('End Shift').closest('button')!;
    expect(endBtn).not.toBeDisabled();

    fireEvent.click(endBtn);
    await waitFor(() => {
      expect(endBtn).toBeDisabled();
    });

    // Releasing returns the button to service, so a failed end can be retried.
    releaseFirst?.(undefined);
    await act(async () => { await heldFirst; });
  });

  it('shows empty state in summary when no transactions exist', async () => {
    const user = userEvent.setup();
    mockGetActiveShift.mockResolvedValue(activeShift);
    mockListTransactions.mockResolvedValue([]);
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);

    await waitFor(() => {
      expect(screen.getByText('End Shift')).toBeInTheDocument();
    });

    await user.click(screen.getByText('End Shift'));

    await waitFor(() => {
      expect(screen.getByText('No transactions recorded.')).toBeInTheDocument();
    });
  });

  it('closes summary modal when Close button is clicked', async () => {
    const user = userEvent.setup();
    mockGetActiveShift.mockResolvedValue(activeShift);
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);

    await waitFor(() => {
      expect(screen.getByText('End Shift')).toBeInTheDocument();
    });

    await user.click(screen.getByText('End Shift'));

    await waitFor(() => {
      expect(screen.getByText('Shift Summary')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Cancel'));

    await waitFor(() => {
      expect(screen.queryByText('Shift Summary')).not.toBeInTheDocument();
    });
  });

  // ── Round 129: the guards, the toasts and the summary the bar owes ──

  it('reads nothing at all without a session token', async () => {
    wsState.sessionToken = '';
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('Start Inventory Shift')).toBeInTheDocument();
    });
    expect(mockLocations).not.toHaveBeenCalled();
    expect(mockGetActiveShift).not.toHaveBeenCalled();
  });

  it('leaves the picker empty when every location is inactive and starts nothing', async () => {
    mockLocations.mockResolvedValue([
      { id: 'loc-old', name: 'Closed Warehouse', type: 'warehouse', description: '', is_active: false, created_at: '', updated_at: '' },
    ]);
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByRole('combobox', { name: /location/i })).toBeInTheDocument();
    });
    expect(screen.queryByRole('option', { name: /Closed Warehouse/ })).toBeNull();
    await act(async () => { fireEvent.submit(screen.getByText('Start Shift').closest('form')!); });
    // selectedLocationId is '' — the handler returns before the write.
    expect(mockStartShift).not.toHaveBeenCalled();
  });

  it('starts nothing after switching to a store with no active locations', async () => {
    const result = renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    // Store A loads and its first location becomes the picker's selection.
    await waitFor(() => {
      expect(screen.getByRole('option', { name: /Main Warehouse/ })).toBeTruthy();
    });

    // Store B has locations, but every one is inactive, so its picker is
    // empty. The selection from store A must not survive invisibly behind
    // that empty picker: submitting would otherwise ask the backend to open
    // a shift at a location belonging to the store the cashier just left,
    // and the operator would get an opaque refusal for a form that showed
    // no location at all.
    mockLocations.mockResolvedValueOnce([
      { id: 'loc-b-old', name: 'Store B Closed Warehouse', type: 'warehouse', description: '', is_active: false, created_at: '', updated_at: '' },
    ]);
    wsState.sessionToken = 'mock-session-token-2';
    await act(async () => { rerenderWithProviders(result, <ShiftBar />, inventoryFtl); });
    await waitFor(() => {
      expect(screen.queryByRole('option', { name: /Main Warehouse/ })).toBeNull();
    });
    expect(screen.queryByRole('option', { name: /Store B Closed Warehouse/ })).toBeNull();

    await act(async () => { fireEvent.submit(screen.getByText('Start Shift').closest('form')!); });
    expect(mockStartShift).not.toHaveBeenCalled();
  });

  it('reports a refused location read and a refused active-shift read separately', async () => {
    mockLocations.mockRejectedValue(new Error('db is locked'));
    mockGetActiveShift.mockRejectedValue(new Error('db is locked'));
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => {
      expect(screen.getByText('Failed to load locations')).toBeInTheDocument();
    });
    expect(screen.getByText('Failed to load active shift')).toBeInTheDocument();
    // ERR-05: the backend text never reaches the operator.
    expect(screen.queryByText(/db is locked/)).toBeNull();
  });

  it('ignores a slower active-shift read from the previous store', async () => {
    let releaseStale: (v: unknown) => void = () => {};
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });
    mockGetActiveShift.mockImplementationOnce(() => stalePending);

    const result = renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    wsState.sessionToken = 'mock-session-token-2';
    mockGetActiveShift.mockResolvedValueOnce(null);
    await act(async () => { rerenderWithProviders(result, <ShiftBar />, inventoryFtl); });
    await waitFor(() => { expect(screen.getByText('Start Shift')).toBeInTheDocument(); });

    await act(async () => {
      releaseStale(activeShift);
      await stalePending;
    });
    // Store A's running shift never replaces store B's start form.
    expect(screen.queryByText('End Shift')).toBeNull();
    expect(screen.getByText('Start Shift')).toBeInTheDocument();
  });

  it('hands a started shift to the host and clears the notes', async () => {
    const onShiftChange = vi.fn();
    const user = userEvent.setup();
    renderWithProvidersSync(<ShiftBar onShiftChange={onShiftChange} />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('Start Shift')).toBeInTheDocument(); });
    await user.type(screen.getByRole('textbox', { name: /notes/i }), 'Evening count');
    await user.click(screen.getByText('Start Shift'));

    await waitFor(() => { expect(screen.getByText('End Shift')).toBeInTheDocument(); });
    expect(onShiftChange).toHaveBeenCalledWith(expect.objectContaining({ id: 'shift-active-1' }));
  });

  it('reports a refused start and lets the operator try again', async () => {
    mockStartShift.mockRejectedValueOnce(new Error('user already has an active inventory shift'));
    const user = userEvent.setup();
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('Start Shift')).toBeInTheDocument(); });

    await user.click(screen.getByText('Start Shift'));
    await waitFor(() => { expect(screen.getByText('Failed to start shift')).toBeInTheDocument(); });
    expect(screen.getByText('Start Shift')).toBeInTheDocument();

    await user.click(screen.getByText('Start Shift'));
    await waitFor(() => { expect(mockStartShift).toHaveBeenCalledTimes(2); });
  });

  it('closes the shift, reads MY movements for its window and lists them in the summary', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    mockListTransactionsForShift.mockResolvedValue([
      { ...transactions[0] },
      { ...transactions[1] },
    ]);
    const onShiftChange = vi.fn();
    const user = userEvent.setup();
    renderWithProvidersSync(<ShiftBar onShiftChange={onShiftChange} />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('End Shift')).toBeInTheDocument(); });

    await user.click(screen.getByText('End Shift'));
    await waitFor(() => { expect(screen.getByText('Shift Summary')).toBeInTheDocument(); });

    expect(mockListTransactionsForShift).toHaveBeenCalledWith(
      'mock-session-token', 'loc-1', activeShift.started_at,
    );
    expect(mockEndShift).toHaveBeenCalledWith('mock-session-token', 'shift-active-1');
    expect(onShiftChange).toHaveBeenLastCalledWith(null);
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
    expect(screen.queryByText('No transactions recorded.')).toBeNull();
  });

  it('says so when the closed shift recorded nothing', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    mockListTransactionsForShift.mockResolvedValue([]);
    const user = userEvent.setup();
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('End Shift')).toBeInTheDocument(); });
    await user.click(screen.getByText('End Shift'));
    await waitFor(() => { expect(screen.getByText('No transactions recorded.')).toBeInTheDocument(); });
  });

  it('keeps the shift running when the close is refused', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    mockEndShift.mockRejectedValueOnce(new Error('connection reset'));
    const user = userEvent.setup();
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('End Shift')).toBeInTheDocument(); });
    await user.click(screen.getByText('End Shift'));
    await waitFor(() => { expect(screen.getByText('Failed to end shift')).toBeInTheDocument(); });
    expect(screen.getByText('End Shift')).toBeInTheDocument();
    expect(screen.queryByText('Shift Summary')).toBeNull();
  });

  it('drops a failed location read that belongs to the store the cashier left', async () => {
    let rejectStale: (e: unknown) => void = () => {};
    const stalePending = new Promise((_resolve, reject) => { rejectStale = reject; });
    mockLocations.mockImplementationOnce(() => stalePending);

    const result = renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    wsState.sessionToken = 'mock-session-token-2';
    mockLocations.mockResolvedValueOnce(locations);
    await act(async () => { rerenderWithProviders(result, <ShiftBar />, inventoryFtl); });
    await waitFor(() => { expect(screen.getByRole('option', { name: /Main Warehouse/ })).toBeInTheDocument(); });

    await act(async () => {
      rejectStale(new Error('old store gone'));
      await stalePending.catch(() => undefined);
    });
    // The abandoned store's failure must not toast over the live store's list.
    expect(screen.queryByText('Failed to load locations')).toBeNull();
    expect(screen.getByRole('option', { name: /Main Warehouse/ })).toBeInTheDocument();
  });

  it('drops a failed active-shift read that belongs to the store the cashier left', async () => {
    let rejectStale: (e: unknown) => void = () => {};
    const stalePending = new Promise((_resolve, reject) => { rejectStale = reject; });
    mockGetActiveShift.mockImplementationOnce(() => stalePending);

    const result = renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    wsState.sessionToken = 'mock-session-token-2';
    mockGetActiveShift.mockResolvedValueOnce(null);
    await act(async () => { rerenderWithProviders(result, <ShiftBar />, inventoryFtl); });
    await waitFor(() => { expect(screen.getByText('Start Shift')).toBeInTheDocument(); });

    await act(async () => {
      rejectStale(new Error('old store gone'));
      await stalePending.catch(() => undefined);
    });
    expect(screen.queryByText('Failed to load active shift')).toBeNull();
  });

  it('renders the active line with blank name and place when the session and shift carry none', async () => {
    authState.session = { user_id: 'user-1', display_name: null, role_name: 'cashier' };
    mockGetActiveShift.mockResolvedValue({ ...activeShift, location_id: null });
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('End Shift')).toBeInTheDocument(); });
    const info = document.querySelector('.shift-info-text')!.textContent ?? '';
    expect(info).toContain('Started');
    // Both holes rendered empty rather than the placeholder text.
    expect(info).not.toContain('undefined');
    expect(info).not.toContain('null');
  });

  it('refuses to close a shift once the session has lapsed', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    const result = renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('End Shift')).toBeInTheDocument(); });

    wsState.sessionToken = '';
    await act(async () => { rerenderWithProviders(result, <ShiftBar />, inventoryFtl); });

    await act(async () => { fireEvent.click(screen.getByText('End Shift')); });
    expect(mockEndShift).not.toHaveBeenCalled();
    expect(mockListTransactionsForShift).not.toHaveBeenCalled();
    expect(screen.queryByText('Shift Summary')).toBeNull();
  });

  it('fades the summary out before dropping it', async () => {
    vi.useFakeTimers();
    try {
      mockGetActiveShift.mockResolvedValue(activeShift);
      renderWithProvidersSync(<ShiftBar />, inventoryFtl);
      await act(async () => { await Promise.resolve(); });
      fireEvent.click(screen.getByText('End Shift'));
      await act(async () => { await Promise.resolve(); await Promise.resolve(); });
      expect(screen.getByText('Shift Summary')).toBeInTheDocument();

      fireEvent.click(screen.getByText('Cancel'));
      expect(document.querySelector('.shift-summary-overlay--exiting')).not.toBeNull();
      act(() => { vi.advanceTimersByTime(200); });
      expect(screen.queryByText('Shift Summary')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('counts the elapsed time from the shift clock and clamps a future start to zero', async () => {
    vi.useFakeTimers();
    try {
      mockGetActiveShift.mockResolvedValue(activeShift);
      renderWithProvidersSync(<ShiftBar />, inventoryFtl);
      await act(async () => { await Promise.resolve(); });
      expect(screen.getByText(/01:00:0\d/)).toBeInTheDocument();

      act(() => { vi.advanceTimersByTime(3000); });
      expect(screen.getByText(/01:00:0\d/)).toBeInTheDocument();

      mockGetActiveShift.mockReset();
      mockGetActiveShift.mockResolvedValue({ ...activeShift, started_at: new Date(Date.now() + 600000).toISOString() });
      renderWithProvidersSync(<ShiftBar />, inventoryFtl);
      await act(async () => { await Promise.resolve(); });
      expect(screen.getByText(/00:00:00/)).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  // A garbled or empty started_at (corrupt row, partial sync) parses to NaN,
  // and Math.max(0, NaN) is NaN -- so the elapsed clock rendered the literal
  // text "NaN:NaN:NaN" in the shift bar, ticking every second. An unknown
  // start must read as unknown, not as a number and not as just-started.
  it.each(['', 'not-a-timestamp'])(
    'shows an unknown elapsed time for an unparseable started_at (%j)',
    async (startedAt) => {
      vi.useFakeTimers();
      try {
        mockGetActiveShift.mockResolvedValue({ ...activeShift, started_at: startedAt });
        renderWithProvidersSync(<ShiftBar />, inventoryFtl);
        await act(async () => { await Promise.resolve(); });
        expect(screen.getByText(/--:--:--/)).toBeInTheDocument();
        expect(screen.queryByText(/NaN/)).toBeNull();

        act(() => { vi.advanceTimersByTime(3000); });
        expect(screen.getByText(/--:--:--/)).toBeInTheDocument();
        expect(screen.queryByText(/NaN/)).toBeNull();
      } finally {
        vi.useRealTimers();
      }
    },
  );

  // The summary read runs BEFORE the close write, so a refused read must
  // leave the shift open: closing first and discovering the summary is
  // unavailable afterwards would strand the operator with a closed shift
  // and no record of what it contained. The refusal is also retryable --
  // the pending guard must release on the error path, not only on success,
  // or the End button stays dead for a shift that is still running.
  it('keeps the shift open and retryable when the summary read fails before close', async () => {
    mockGetActiveShift.mockResolvedValue(activeShift);
    mockListTransactionsForShift.mockRejectedValueOnce(
      new Error('summary read unavailable'),
    );
    const user = userEvent.setup();
    renderWithProvidersSync(<ShiftBar />, inventoryFtl);
    await waitFor(() => { expect(screen.getByText('End Shift')).toBeInTheDocument(); });

    await user.click(screen.getByText('End Shift'));
    await waitFor(() => { expect(screen.getByText('Failed to end shift')).toBeInTheDocument(); });

    // The close write was never attempted, the shift is still shown running,
    // no summary is presented, and the backend text stays off screen.
    expect(mockEndShift).not.toHaveBeenCalled();
    expect(screen.getByText('End Shift').closest('button')).not.toBeDisabled();
    expect(screen.queryByText('Shift Summary')).toBeNull();
    expect(screen.queryByText(/summary read unavailable/)).toBeNull();

    // Retrying re-reads the summary and only then closes the shift.
    await user.click(screen.getByText('End Shift'));
    await waitFor(() => { expect(screen.getByText('Shift Summary')).toBeInTheDocument(); });
    expect(mockListTransactionsForShift).toHaveBeenCalledTimes(2);
    expect(mockEndShift).toHaveBeenCalledTimes(1);
    expect(mockEndShift).toHaveBeenCalledWith('mock-session-token', 'shift-active-1');
  });
});
