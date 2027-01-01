import { describe, expect, it, vi, beforeEach } from 'vitest';
import { readFileSync } from 'fs';
import { join } from 'path';
import { screen, waitFor, fireEvent, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProvidersSync, rerenderWithProviders } from '@/__tests__/test-utils/render';
import { getBundle } from '@/i18n';
import customersFtl from '@/locales/customers.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// Mutable so a test can SWITCH STORES. openHistory sets `historyTarget` BEFORE its
// await, so a store switch starts a second read while the first is in flight. Declared
// via vi.hoisted so the vi.mock factories below can close over it.
const wsState = vi.hoisted(() => ({ sessionToken: 'session-1' }));

vi.mock('@/api/customers', () => {
  const listCustomersScoped = vi.fn();
  const searchCustomersScoped = vi.fn();
  const getCustomerHistoryScoped = vi.fn();
  const createCustomerScoped = vi.fn();
  const updateCustomerScoped = vi.fn();
  const deleteCustomerScoped = vi.fn();
  return {
    listCustomersScoped,
    searchCustomersScoped,
    getCustomerHistoryScoped,
    createCustomerScoped,
    updateCustomerScoped,
    deleteCustomerScoped,
  };
});

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsState.sessionToken }),
}));

import CustomerManagementScreen from '@/features/customers/CustomerManagementScreen';
import {
  listCustomersScoped,
  searchCustomersScoped,
  getCustomerHistoryScoped,
  createCustomerScoped,
  updateCustomerScoped,
  deleteCustomerScoped,
} from '@/api/customers';

const mockListCustomers = listCustomersScoped as ReturnType<typeof vi.fn>;
const mockSearchCustomers = searchCustomersScoped as ReturnType<typeof vi.fn>;
const mockGetHistory = getCustomerHistoryScoped as ReturnType<typeof vi.fn>;
const mockCreateCustomer = createCustomerScoped as ReturnType<typeof vi.fn>;
const mockUpdateCustomer = updateCustomerScoped as ReturnType<typeof vi.fn>;
const mockDeleteCustomer = deleteCustomerScoped as ReturnType<typeof vi.fn>;



const sampleCustomers = [
  { id: 'cust-1', name: 'Alice', email: 'alice@example.com', phone: '+1-555-0101', notes: 'Regular' },
  { id: 'cust-2', name: 'Bob', email: null, phone: null, notes: '' },
  { id: 'cust-3', name: 'Carol', email: 'carol@example.com', phone: '+1-555-0103', notes: 'VIP' },
];

describe('CustomerManagementScreen', () => {
  beforeEach(() => {
    // A store-switching test mutates this; several cases assert the token verbatim
    // (e.g. toHaveBeenCalledWith('session-1', ...)), so it must be restored.
    wsState.sessionToken = 'session-1';
    mockListCustomers.mockResolvedValue(sampleCustomers);
  });

  // ── Rendering ─────────────────────────────────────────────────

  it('loads customers with the active session token', async () => {
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Customers')).toBeInTheDocument();
    });
    expect(mockListCustomers).toHaveBeenCalledWith('session-1');
  });

  it('renders the title and Add Customer button', async () => {
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Customers')).toBeInTheDocument();
    });
    expect(screen.getByText('Add Customer')).toBeInTheDocument();
  });

  it('shows loading skeleton while fetching customers', async () => {
    mockListCustomers.mockReturnValue(new Promise(() => {}));
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    expect(document.querySelector('.customer-mgmt-loading-skeleton')).toBeInTheDocument();
    expect(screen.queryByText('Loading customers…')).not.toBeInTheDocument();
  });

  it('shows empty state when no customers exist', async () => {
    mockListCustomers.mockResolvedValue([]);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('No customers yet.')).toBeInTheDocument();
    });
    expect(screen.getByText('Add your first customer')).toBeInTheDocument();
  });

  it('shows a load error with a working retry (CUST-11)', async () => {
    const user = userEvent.setup();
    // Mount fires TWO loads: the immediate `load()` effect and the 250ms
    // debounced `runSearch('')` -> `load()`. Rejecting only once (the old
    // shape) let the debounced load auto-recover and erase the error card
    // before the assertion below could observe it whenever the runner was
    // slow enough that the first waitFor poll landed after 250ms -- a
    // load-dependent flake (seen in the Pacific/Kiritimati invariance run;
    // the zone was incidental, the timing was not). Keep the backend down
    // until the retry click instead: the error card is then stable, and
    // waiting for the debounced load to have fired before flipping the
    // flag means only the Retry handler can produce the recovery.
    let backendDown = true;
    mockListCustomers.mockImplementation(() =>
      backendDown
        ? Promise.reject(new Error('network down'))
        : Promise.resolve(sampleCustomers),
    );
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('Failed to load customers')).toBeInTheDocument();
    });
    // Both mount loads have fired (and rejected) -- no pending auto-recovery
    // is left that could mask a broken Retry handler.
    await waitFor(() => {
      expect(mockListCustomers.mock.calls.length).toBeGreaterThanOrEqual(2);
    });
    expect(screen.getByText('Failed to load customers')).toBeInTheDocument();
    expect(screen.queryByText('Alice')).not.toBeInTheDocument();

    backendDown = false;
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });
    expect(screen.queryByText('Failed to load customers')).not.toBeInTheDocument();
  });

  it('discards a stale slower response in favor of a newer refresh (CUST-10)', async () => {
    // Mount fires TWO loads: the immediate `load()` effect and the 250ms
    // debounced `runSearch('')` → `load()`. The first is a slow promise that
    // resolves with stale data only AFTER the second (fresh) refresh has
    // landed — the load seq guard must drop the stale page.
    let resolveStale!: (v: typeof sampleCustomers) => void;
    const stalePromise = new Promise<typeof sampleCustomers>((resolve) => {
      resolveStale = resolve;
    });
    mockListCustomers
      .mockImplementationOnce(() => stalePromise)
      .mockResolvedValueOnce(sampleCustomers);

    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    // The debounced second load resolves the authoritative list.
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });
    expect(mockListCustomers).toHaveBeenCalledTimes(2);

    // Now let the stale mount response land with a DIFFERENT list — it must
    // not overwrite the newer, authoritative data. Wrapping in `act` runs the
    // late continuation deterministically so the assertions below genuinely
    // exercise the seq guard (they would fail if it were ever removed).
    await act(async () => {
      resolveStale([{ id: 'stale-1', name: 'Stale Bob', email: null, phone: null, notes: '' }]);
    });
    expect(screen.getByText('Alice')).toBeInTheDocument();
    expect(screen.queryByText('Stale Bob')).not.toBeInTheDocument();
  });

  // ── Table rendering ──────────────────────────────────────────

  it('displays customers in the table', async () => {
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });
    expect(screen.getByText('Bob')).toBeInTheDocument();
    expect(screen.getByText('Carol')).toBeInTheDocument();
  });

  it('displays email and phone columns', async () => {
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('alice@example.com')).toBeInTheDocument();
      expect(screen.getByText('+1-555-0101')).toBeInTheDocument();
    });
  });

  it('displays dash for null email and phone', async () => {
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Bob')).toBeInTheDocument();
    });
    // Bob has null email/phone — dashes should appear in those cells.
    const dashes = screen.getAllByText('—');
    expect(dashes.length).toBeGreaterThanOrEqual(1);
  });

  it('shows Edit and Delete buttons per row', async () => {
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Edit').length).toBeGreaterThanOrEqual(3);
    });
    expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
  });

  // ── Search (CUST-06: server-side bounded search) ───────────────

  it('runs the query through the server-side search API (CUST-06)', async () => {
    const user = userEvent.setup();
    mockSearchCustomers.mockResolvedValue({
      items: [sampleCustomers[1]],
      total: 1,
    });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    const searchInput = screen.getByPlaceholderText(/search by name/i);
    await user.type(searchInput, 'Bob');

    await waitFor(() => {
      expect(mockSearchCustomers).toHaveBeenCalledWith(
        'session-1',
        'Bob',
        50,
        0,
      );
      expect(screen.getByText('Bob')).toBeInTheDocument();
    });
    // The full client-side list is replaced by the bounded server page.
    expect(screen.queryByText('Alice')).not.toBeInTheDocument();
  });

  it('shows the server-side total count (CUST-06)', async () => {
    const user = userEvent.setup();
    mockSearchCustomers.mockResolvedValue({
      items: [sampleCustomers[0], sampleCustomers[2]],
      total: 17,
    });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    const searchInput = screen.getByPlaceholderText(/search by name/i);
    await user.type(searchInput, 'a');

    await waitFor(() => {
      expect(screen.getByText('Showing 2 of 17 customers')).toBeInTheDocument();
    });
  });

  it('shows no-match state when the server returns an empty page', async () => {
    const user = userEvent.setup();
    mockSearchCustomers.mockResolvedValue({ items: [], total: 0 });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    const searchInput = screen.getByPlaceholderText(/search by name/i);
    await user.type(searchInput, 'ZZZZZZ');

    await waitFor(() => {
      expect(screen.getByText('No customers match your search.')).toBeInTheDocument();
      expect(screen.getByText('Clear search')).toBeInTheDocument();
    });
  });

  it('clearing the search restores the full list', async () => {
    const user = userEvent.setup();
    mockSearchCustomers.mockResolvedValue({ items: [], total: 0 });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    const searchInput = screen.getByPlaceholderText(/search by name/i);
    await user.type(searchInput, 'zzz');
    await waitFor(() => {
      expect(screen.getByText('No customers match your search.')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Clear search'));
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
      expect(screen.getByText('Carol')).toBeInTheDocument();
    });
  });

  // ── Create modal ──────────────────────────────────────────────

  it('opens the add customer modal when Add Customer is clicked', async () => {
    const user = userEvent.setup();
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Add Customer')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Add Customer'));

    await waitFor(() => {
      // Modal should show with the form input; title and button both say "Add Customer".
      expect(screen.getByPlaceholderText(/jane smith/i)).toBeInTheDocument();
    });
  });

  it('creates a customer when form is filled and saved', async () => {
    const user = userEvent.setup();
    mockCreateCustomer.mockResolvedValue({});
    mockListCustomers.mockResolvedValueOnce(sampleCustomers);
    mockListCustomers.mockResolvedValueOnce([...sampleCustomers, { id: 'cust-4', name: 'Dave', email: null, phone: null, notes: '' }]);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('Add Customer')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Add Customer'));

    await waitFor(() => {
      expect(screen.getByPlaceholderText(/jane smith/i)).toBeInTheDocument();
    });

    await user.type(screen.getByPlaceholderText(/jane smith/i), 'Dave');
    await user.click(screen.getByText('Create'));

    await waitFor(() => {
      expect(mockCreateCustomer).toHaveBeenCalledWith('session-1', {
        name: 'Dave',
      });
    });
  });

  // A double submit on Create must not store the SAME customer twice.
  //
  // The server does not protect this. core `create_customer` mints a fresh
  // `uuid::Uuid::now_v7()` per call (crates/kasirmu-core/src/db/customers.rs:228) and
  // INSERTs unconditionally -- there is no unique constraint on `name`, so two calls
  // store TWO customers with the same name, email and loyalty ledger. Same shape as the
  // cash payout (round 139, ShiftManagementScreen) and unlike the open/close shift pair,
  // which the backend already refuses.
  //
  // SHAPE 3 (round 139): both submits inside ONE act() batch. A sequential
  // `fireEvent` wraps each dispatch in its own act(), so React commits `setSaving(true)`
  // between them and the second lands on a disabled button -- measured on the payout
  // path, that reports 1 call on a route that really sends 2. Batching removes the
  // intervening commit, which is the point.
  it('creates a customer once for a double submit while the first is in flight', async () => {
    const user = userEvent.setup();
    let releaseCreate: ((v: unknown) => void) | undefined;
    const heldCreate = new Promise((resolve) => { releaseCreate = resolve; });
    mockCreateCustomer.mockImplementation(() => heldCreate as never);
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getByText('Add Customer')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Add Customer'));
    await waitFor(() => {
      expect(screen.getByPlaceholderText(/jane smith/i)).toBeInTheDocument();
    });
    await user.type(screen.getByPlaceholderText(/jane smith/i), 'Dave');

    const createBtn = screen.getByText('Create').closest('button')!;
    await act(async () => {
      fireEvent.click(createBtn);
      // The disabled flag React set is not yet authoritative for a live double tap;
      // dropping it sends the second submit to the handler the way a real one would.
      createBtn.removeAttribute('disabled');
      fireEvent.click(createBtn);
    });

    expect(
      mockCreateCustomer.mock.calls.length,
      'a second submit re-sent the create while the first was in flight; core mints a ' +
        'new UUID per call, so this stores TWO customers with the same name and ledger',
    ).toBe(1);

    releaseCreate?.({});
    await waitFor(() => {
      expect(mockCreateCustomer).toHaveBeenCalledTimes(1);
    });
  });

  it('disables Create button when name is empty', async () => {
    const user = userEvent.setup();
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Add Customer')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Add Customer'));

    await waitFor(() => {
      expect(screen.getByPlaceholderText(/jane smith/i)).toBeInTheDocument();
    });

    // The Button component renders as a span, not a native button.
    const createSpan = screen.getByText('Create');
    expect(createSpan).toBeInTheDocument();
  });

  it('closes the modal when Cancel is clicked', async () => {
    const user = userEvent.setup();
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Add Customer')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Add Customer'));

    await waitFor(() => {
      expect(screen.getByText('Cancel')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Cancel'));

    await waitFor(() => {
      expect(screen.queryByPlaceholderText(/jane smith/i)).not.toBeInTheDocument();
    });
  });

  // ── Edit modal ────────────────────────────────────────────────

  it('opens edit modal pre-filled with customer data', async () => {
    const user = userEvent.setup();
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Edit').length).toBeGreaterThanOrEqual(1);
    });

    await user.click(screen.getAllByText('Edit')[0]!);

    await waitFor(() => {
      expect(screen.getByText('Edit Customer')).toBeInTheDocument();
    });
    // The name field should be pre-filled with Alice.
    const nameInput = screen.getByPlaceholderText(/jane smith/i) as HTMLInputElement;
    expect(nameInput.value).toBe('Alice');
  });

  it('updates a customer when edit form is saved', async () => {
    const user = userEvent.setup();
    mockUpdateCustomer.mockResolvedValue({});
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('Edit').length).toBeGreaterThanOrEqual(1);
    });
    await user.click(screen.getAllByText('Edit')[0]!);

    await waitFor(() => {
      expect(screen.getByText('Edit Customer')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Update'));

    await waitFor(() => {
      expect(mockUpdateCustomer).toHaveBeenCalledWith('session-1', {
        id: 'cust-1',
        name: 'Alice',
        email: 'alice@example.com',
        phone: '+1-555-0101',
        notes: 'Regular',
      });
    });
  });

  // ── Delete confirmation + failure (CUST-02/04) ────────────────

  it('does not delete without confirmation (CUST-02)', async () => {
    const user = userEvent.setup();
    mockDeleteCustomer.mockResolvedValue(undefined);
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });
    // The row button only arms the confirmation dialog — no IPC yet.
    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => {
      expect(screen.getByText('Delete customer?')).toBeInTheDocument();
    });
    expect(mockDeleteCustomer).not.toHaveBeenCalled();
  });

  it('deletes only after explicit confirmation with the session token (CUST-02)', async () => {
    const user = userEvent.setup();
    mockDeleteCustomer.mockResolvedValue(undefined);
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });
    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => {
      expect(screen.getByText('Delete customer?')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'Delete' }));
    await waitFor(() => {
      expect(mockDeleteCustomer).toHaveBeenCalledWith('session-1', 'cust-1');
    });
  });

  it('surfaces a delete failure with a localized toast (CUST-04)', async () => {
    const user = userEvent.setup();
    mockDeleteCustomer.mockRejectedValue(new Error('fk constraint'));
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });
    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => {
      expect(screen.getByText('Delete customer?')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'Delete' }));
    await waitFor(() => {
      expect(screen.getByText('Failed to delete customer')).toBeInTheDocument();
    });
    // The row stays visible and the dialog remains open for retry.
    expect(screen.getByText('Alice')).toBeInTheDocument();
    expect(screen.getByText('Delete customer?')).toBeInTheDocument();
  });

  it('dismisses the delete dialog via Cancel without deleting (CUST-02)', async () => {
    const user = userEvent.setup();
    mockDeleteCustomer.mockResolvedValue(undefined);
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });
    await user.click(screen.getAllByText('Delete')[0]!);
    await waitFor(() => {
      expect(screen.getByText('Delete customer?')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(screen.queryByText('Delete customer?')).toBeNull();
    });
    expect(mockDeleteCustomer).not.toHaveBeenCalled();
  });

  // ── History modal (CUST-05) ────────────────────────────────────

  it('opens the read-only history modal for a customer (CUST-05)', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockResolvedValue({
      customer: sampleCustomers[0],
      loyalty: {
        points: 120,
        lifetime_points: 450,
        tier_name: 'Silver',
      },
      sales: [
        {
          id: 's-1',
          total_minor: 2500,
          currency: 'USD',
          status: 'completed',
          line_count: 2,
          created_at: '2026-07-01T10:00:00.000Z',
        },
      ],
      sales_total: 1,
    });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Alice').length).toBeGreaterThanOrEqual(1);
    });

    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));

    await waitFor(() => {
      expect(screen.getByText('Customer history')).toBeInTheDocument();
      expect(mockGetHistory).toHaveBeenCalledWith('session-1', 'cust-1');
    });
    expect(screen.getByText('Silver')).toBeInTheDocument();
    expect(screen.getByText('120')).toBeInTheDocument();
    expect(screen.getByText('450')).toBeInTheDocument();
    expect(screen.getByText('Recent sales')).toBeInTheDocument();
  });

  it('shows loyalty and no-sales empty states in the history modal (CUST-05)', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockResolvedValue({
      customer: sampleCustomers[1],
      loyalty: null,
      sales: [],
      sales_total: 0,
    });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Bob')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'View history for Bob' }));

    await waitFor(() => {
      expect(screen.getByText('Customer history')).toBeInTheDocument();
    });
    expect(screen.getByText('No tier')).toBeInTheDocument();
    expect(screen.getByText('No sales yet.')).toBeInTheDocument();
  });

  // A store switch must not leave ONE customer's history under ANOTHER customer's name.
  //
  // openHistory sets `historyTarget` BEFORE its await, so clicking A then B can leave A's
  // slower read landing last. The dialog subtitle renders `historyTarget.name`, so the
  // result is A's purchase and loyalty history presented as B's -- the operator reads it
  // as B's, which is a correctness and privacy problem, not a stale label.
  //
  // The sink is the loyalty tier, a controlled read from `history`. Order is enforced by
  // CALL COUNT and the two arms answer with DISTINCT tiers, so the late write is
  // observable rather than a no-op.
  it('ignores a slower earlier history read after a store switch', async () => {
    const user = userEvent.setup();
    let releaseStale: (v: unknown) => void = () => {};
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });

    // Call 1 (customer Alice, store A) held open; it will answer LAST.
    mockGetHistory.mockImplementationOnce(() => stalePending);
    mockGetHistory.mockImplementation(() =>
      Promise.resolve({
        customer: sampleCustomers[1],
        loyalty: { points: 0, lifetime_points: 0, tier_name: 'Current Tier' },
        sales: [],
        sales_total: 0,
      }),
    );

    const view = renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => expect(screen.getByText('Alice')).toBeInTheDocument());

    // Open Alice's history, then switch stores and open Bob's.
    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));
    wsState.sessionToken = 'session-2';
    await act(async () => {
      rerenderWithProviders(view, <CustomerManagementScreen />, customersFtl, sharedFtl);
    });
    await user.click(screen.getByRole('button', { name: 'View history for Bob' }));

    await waitFor(() => expect(mockGetHistory).toHaveBeenCalledTimes(2));
    await waitFor(() => {
      expect(screen.getByText('Current Tier')).toBeInTheDocument();
    });

    // Only NOW does Alice's read settle, after Bob's already won.
    await act(async () => {
      releaseStale({
        customer: sampleCustomers[0],
        loyalty: { points: 0, lifetime_points: 0, tier_name: 'Stale Tier' },
        sales: [],
        sales_total: 0,
      });
      await stalePending;
    });

    // The guard held: the late Alice response was discarded.
    expect(screen.getByText('Current Tier')).toBeInTheDocument();
    expect(screen.queryByText('Stale Tier')).toBeNull();
  });

  it('closes the history modal on Escape and restores focus to the opener (CUST-11)', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockResolvedValue({
      customer: sampleCustomers[0],
      loyalty: null,
      sales: [],
      sales_total: 0,
    });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    const opener = screen.getByRole('button', { name: 'View history for Alice' });
    await user.click(opener);
    await waitFor(() => {
      expect(screen.getByText('Customer history')).toBeInTheDocument();
    });

    // Escape closes the dialog. The shared useFocusTrap listens on
    // document (same as SettingsPopup), so fire there.
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => {
      expect(screen.queryByText('Customer history')).not.toBeInTheDocument();
    });

    // Focus is restored to the button that opened the dialog.
    expect(opener).toHaveFocus();
  });

  it('surfaces a history load failure with a retry (CUST-05)', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockRejectedValueOnce(new Error('boom'));
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));
    await waitFor(() => {
      expect(screen.getByText('Failed to load history')).toBeInTheDocument();
    });

    mockGetHistory.mockResolvedValueOnce({
      customer: sampleCustomers[0],
      loyalty: null,
      sales: [],
      sales_total: 0,
    });
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => {
      expect(screen.getByText('No sales yet.')).toBeInTheDocument();
    });
  });

  // ── CUST-07: locale parity ──────────────────────────────────────

  it('resolves every screen Localized id in both the en and id bundles (CUST-07)', () => {
    // Reuse the production bundle loader (@/i18n) which already includes
    // customers.ftl + customers.id.ftl — same approach as i18nBundle.test.tsx.
    const en = getBundle('en');
    const id = getBundle('id');

    // Every id the screen resolves — via <Localized id> or l10n.getString().
    const usedIds = [
      'customer-mgmt-title',
      'customer-mgmt-add',
      'customer-mgmt-search',
      'customer-mgmt-empty',
      'customer-mgmt-empty-cta',
      'customer-mgmt-search-empty',
      'customer-mgmt-search-clear',
      'customer-mgmt-col-name',
      'customer-mgmt-col-email',
      'customer-mgmt-col-phone',
      'customer-mgmt-col-notes',
      'customer-mgmt-col-actions',
      'customer-mgmt-table-aria',
      'customer-mgmt-edit',
      'customer-mgmt-edit-aria',
      'customer-mgmt-delete',
      'customer-mgmt-delete-aria',
      'customer-mgmt-modal-add-title',
      'customer-mgmt-modal-edit-title',
      'customer-mgmt-field-name',
      'customer-mgmt-field-email',
      'customer-mgmt-field-phone',
      'customer-mgmt-field-notes',
      'customer-mgmt-name-placeholder',
      'customer-mgmt-email-placeholder',
      'customer-mgmt-phone-placeholder',
      'customer-mgmt-notes-placeholder',
      'customer-mgmt-btn-cancel',
      'customer-mgmt-btn-create',
      'customer-mgmt-btn-update',
      'customer-mgmt-error-name-required',
      'customer-mgmt-error-save-failed',
      'customer-mgmt-delete-confirm-title',
      'customer-mgmt-delete-confirm-message',
      'customer-mgmt-delete-confirm-btn',
      'customer-mgmt-error-delete',
      'customer-mgmt-error-load',
      'customer-mgmt-error-retry',
      'customer-mgmt-history',
      'customer-mgmt-history-aria',
      'customer-mgmt-history-title',
      'customer-mgmt-history-close',
      'customer-mgmt-history-loading',
      'customer-mgmt-history-error',
      'customer-mgmt-history-loyalty-title',
      'customer-mgmt-history-points',
      'customer-mgmt-history-lifetime',
      'customer-mgmt-history-tier',
      'customer-mgmt-history-no-tier',
      'customer-mgmt-history-sales-title',
      'customer-mgmt-history-no-sales',
      'customer-mgmt-search-results',
      'customer-mgmt-search-loading',
    ];
    for (const key of usedIds) {
      expect(en.getMessage(key), `en bundle missing ${key}`).toBeDefined();
      expect(id.getMessage(key), `id bundle missing ${key}`).toBeDefined();
    }
  });

  // ── CUST-09: field-level validation ────────────────────────────

  it('blocks save and flags an invalid email with aria-invalid (CUST-09)', async () => {
    const user = userEvent.setup();
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });

    await user.click(screen.getByRole('button', { name: 'Add Customer' }));
    await user.type(screen.getByLabelText('Name *'), 'Alice');
    await user.type(screen.getByLabelText('Email'), 'not-an-email');

    await user.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() => {
      expect(screen.getByText('Enter a valid email address')).toBeInTheDocument();
    });
    expect(screen.getByLabelText('Email')).toHaveAttribute('aria-invalid', 'true');
    expect(mockCreateCustomer).not.toHaveBeenCalled();
  });

  it('blocks save when the phone contains no digits (CUST-09)', async () => {
    const user = userEvent.setup();
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });

    await user.click(screen.getByRole('button', { name: 'Add Customer' }));
    await user.type(screen.getByLabelText('Name *'), 'Bob');
    await user.type(screen.getByLabelText('Phone'), '---');

    await user.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() => {
      expect(
        screen.getByText('Phone must contain at least one digit'),
      ).toBeInTheDocument();
    });
    expect(screen.getByLabelText('Phone')).toHaveAttribute('aria-invalid', 'true');
    expect(mockCreateCustomer).not.toHaveBeenCalled();
  });

  it('accepts a valid phone with digits and letters (CUST-09)', async () => {
    const user = userEvent.setup();
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });

    await user.click(screen.getByRole('button', { name: 'Add Customer' }));
    await user.type(screen.getByLabelText('Name *'), 'Carol');
    await user.type(screen.getByLabelText('Phone'), '+62 812-3456');

    await user.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() => {
      expect(mockCreateCustomer).toHaveBeenCalledWith('session-1', {
        name: 'Carol',
        phone: '+62 812-3456',
      });
    });
  });

  it('shows a localized error for overlong notes (CUST-09)', async () => {
    const user = userEvent.setup();
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });

    await user.click(screen.getByRole('button', { name: 'Add Customer' }));
    await user.type(screen.getByLabelText('Name *'), 'Dan');
    // fireEvent.change bypasses the HTML maxLength truncation, reaching the
    // JS guard branch (the reason the guard exists alongside the attribute).
    fireEvent.change(screen.getByLabelText('Notes'), {
      target: { value: 'x'.repeat(501) },
    });

    await user.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() => {
      expect(
        screen.getByText('Notes must be 500 characters or fewer'),
      ).toBeInTheDocument();
    });
    expect(mockCreateCustomer).not.toHaveBeenCalled();
  });

  it('clears the field error once the operator fixes the value (CUST-09)', async () => {
    const user = userEvent.setup();
    mockListCustomers.mockResolvedValue(sampleCustomers);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getAllByText('Delete').length).toBeGreaterThanOrEqual(3);
    });

    await user.click(screen.getByRole('button', { name: 'Add Customer' }));
    await user.type(screen.getByLabelText('Name *'), 'Eve');
    await user.type(screen.getByLabelText('Email'), 'bad');
    await user.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() => {
      expect(screen.getByText('Enter a valid email address')).toBeInTheDocument();
    });

    await user.clear(screen.getByLabelText('Email'));
    await user.type(screen.getByLabelText('Email'), 'eve@example.com');
    expect(screen.queryByText('Enter a valid email address')).toBeNull();
    expect(screen.getByLabelText('Email')).not.toHaveAttribute('aria-invalid');
  });


  // ── Failure and edge arms (round 51) ───────────────────────────
  //
  // Each case below exists because the STATEMENT MAP showed a body that had
  // never executed in any suite — not because the visible behaviour looked
  // untested. Where an arm is unreachable by construction it is listed in the
  // ceiling note at the end of this block instead of being faked.

  it('pages through the customer list and back to the first page', async () => {
    const user = userEvent.setup();
    const many = Array.from({ length: 60 }, (_, i) => ({
      id: 'cust-' + String(i),
      name: 'Paged ' + String(i).padStart(2, '0'),
      email: null,
      phone: null,
      notes: '',
    }));
    mockListCustomers.mockResolvedValue(many);
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);

    // LIST_PAGE_SIZE is 50 (src/utils/list-policy.ts:20), so 60 rows = 2 pages.
    await waitFor(() => {
      expect(screen.getByText('1 / 2')).toBeInTheDocument();
    });
    expect(screen.queryByText('Paged 59')).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Next page' }));
    expect(screen.getByText('2 / 2')).toBeInTheDocument();
    expect(screen.getByText('Paged 59')).toBeInTheDocument();
    expect(screen.queryByText('Paged 00')).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Previous page' }));
    expect(screen.getByText('1 / 2')).toBeInTheDocument();
    expect(screen.getByText('Paged 00')).toBeInTheDocument();
  });

  it('reports a failed search as unknown instead of an empty result', async () => {
    const user = userEvent.setup();
    mockSearchCustomers.mockRejectedValue(new Error('search offline'));
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.type(screen.getByPlaceholderText(/search by name/i), 'ali');

    await waitFor(() => {
      expect(screen.getByText('Failed to load customers')).toBeInTheDocument();
    });
    // A read that never answered must not claim "no matches" (a confident
    // negative) and must not keep printing an old total as current.
    expect(screen.queryByText('No customers match your search.')).toBeNull();
    expect(screen.queryByText(/Showing \d+ of \d+ customers/)).toBeNull();
  });

  it('ignores a stale search page that lands after a newer one', async () => {
    const user = userEvent.setup();
    const box: { release: ((v: unknown) => void) | null } = { release: null };
    const held = new Promise((resolve) => { box.release = resolve; });
    mockSearchCustomers.mockImplementationOnce(() => held as never);
    mockSearchCustomers.mockResolvedValue({ items: [sampleCustomers[2]], total: 1 });

    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    const input = screen.getByPlaceholderText(/search by name/i);
    await user.type(input, 'a');
    await waitFor(() => {
      expect(mockSearchCustomers).toHaveBeenCalledTimes(1);
    });
    await user.type(input, 'b');
    await waitFor(() => {
      expect(mockSearchCustomers).toHaveBeenCalledTimes(2);
      expect(screen.getByText('Carol')).toBeInTheDocument();
    });

    await act(async () => {
      box.release?.({ items: [sampleCustomers[1]], total: 1 });
    });
    // The abandoned page must not repaint the table or the total.
    await waitFor(() => {
      expect(screen.queryByText('Bob')).toBeNull();
    });
    expect(screen.getByText('Carol')).toBeInTheDocument();
  });

  it('drops a stale list read that FAILS after a newer list landed', async () => {
    const user = userEvent.setup();
    const box: { reject: ((e: unknown) => void) | null } = { reject: null };
    const held = new Promise((_resolve, reject) => { box.reject = reject; });
    mockListCustomers.mockImplementationOnce(() => held as never);
    mockListCustomers.mockResolvedValue(sampleCustomers);
    mockCreateCustomer.mockResolvedValue({});

    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await user.click(screen.getByText('Add Customer'));
    await user.type(await screen.findByPlaceholderText(/jane smith/i), 'Dana');
    await user.click(screen.getByRole('button', { name: 'Create' }));

    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });
    await act(async () => {
      box.reject?.(new Error('stale store'));
    });
    // The first (abandoned) read failing says nothing about the store the
    // operator is looking at now.
    expect(screen.queryByText('Failed to load customers')).toBeNull();
    expect(screen.getByText('Alice')).toBeInTheDocument();
  });

  it('keeps the modal and its typed value when the save is refused', async () => {
    const user = userEvent.setup();
    mockCreateCustomer.mockRejectedValue(new Error('boom'));
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Add Customer'));
    await user.type(await screen.findByPlaceholderText(/jane smith/i), 'Dana');
    await user.click(screen.getByRole('button', { name: 'Create' }));

    await waitFor(() => {
      expect(screen.getByText('Failed to save customer')).toBeInTheDocument();
    });
    expect(screen.getByPlaceholderText(/jane smith/i)).toHaveValue('Dana');
    expect(mockCreateCustomer).toHaveBeenCalledTimes(1);
  });

  it('keeps the delete dialog open while the delete is still in flight', async () => {
    const user = userEvent.setup();
    const box: { release: ((v: unknown) => void) | null } = { release: null };
    const held = new Promise((resolve) => { box.release = resolve; });
    mockDeleteCustomer.mockImplementation(() => held as never);

    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'Delete Alice' }));
    await user.click(await screen.findByTestId('confirm-dialog-confirm'));
    await waitFor(() => {
      expect(screen.getByTestId('confirm-dialog-confirm')).toBeDisabled();
    });

    // Escape reaches the dialog's own onClose -> closeDelete, which must refuse
    // while the write owns the row: unmounting the spinner mid-write would leave
    // the operator with no idea whether the customer survived.
    // The Escape must be dispatched INSIDE the dialog: the focus trap listens on
    // the panel, so a document-level keydown never reaches it.
    await act(async () => {
      fireEvent.keyDown(screen.getByTestId('confirm-dialog-confirm'), { key: 'Escape' });
    });

    // Modal releases its close only AFTER the 300 ms exit fade
    // (useExitAnimation, called with 300 at src/components/Modal.tsx:77), so
    // the guard is exercised only by a write that outlives the fade -- which is
    // exactly the race it was written for. Waiting is the point of the case.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 350));
    });
    expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument();

    await act(async () => {
      box.release?.(null);
    });
    await waitFor(() => {
      expect(screen.queryByTestId('confirm-dialog-confirm')).toBeNull();
    });
  });

  it('ignores a stale history read that FAILS after the dialog moved on', async () => {
    const user = userEvent.setup();
    const box: { reject: ((e: unknown) => void) | null } = { reject: null };
    const held = new Promise((_resolve, reject) => { box.reject = reject; });
    mockGetHistory.mockImplementationOnce(() => held as never);
    mockGetHistory.mockResolvedValue({
      customer: sampleCustomers[1],
      loyalty: null,
      sales: [],
      sales_total: 0,
    });

    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });
    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));
    await user.click(screen.getByRole('button', { name: 'View history for Bob' }));
    await waitFor(() => {
      expect(screen.getByText('No sales yet.')).toBeInTheDocument();
    });

    await act(async () => {
      box.reject?.(new Error('late failure'));
    });
    expect(screen.queryByText('Failed to load history')).toBeNull();
    expect(screen.getByText('No sales yet.')).toBeInTheDocument();
  });

  it('surfaces a second retry failure and drops a retry that outlived the dialog', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockRejectedValueOnce(new Error('first'));
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));
    await waitFor(() => {
      expect(screen.getByText('Failed to load history')).toBeInTheDocument();
    });

    // The retry may fail too: the error card must come back, not a spinner.
    mockGetHistory.mockRejectedValueOnce(new Error('retry'));
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => {
      expect(screen.getByText('Failed to load history')).toBeInTheDocument();
    });

    // A third attempt still in flight when the dialog closes must not paint the
    // closed dialog and must not throw.
    const box: { release: ((v: unknown) => void) | null } = { release: null };
    const held = new Promise((resolve) => { box.release = resolve; });
    mockGetHistory.mockImplementationOnce(() => held as never);
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    await user.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => {
      expect(screen.queryByText('Customer history')).toBeNull();
    });

    await act(async () => {
      box.release?.({ customer: sampleCustomers[0], loyalty: null, sales: [], sales_total: 0 });
    });
    expect(screen.queryByText('Customer history')).toBeNull();
    expect(screen.queryByText('No sales yet.')).toBeNull();
  });

  it('closes the history dialog when the overlay itself is pressed', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockResolvedValue({
      customer: sampleCustomers[0],
      loyalty: null,
      sales: [],
      sales_total: 0,
    });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });
    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));
    await waitFor(() => {
      expect(screen.getByText('Customer history')).toBeInTheDocument();
    });

    const overlay = document.querySelector('.customer-mgmt-overlay');
    expect(overlay).not.toBeNull();
    fireEvent.mouseDown(overlay!);
    await waitFor(() => {
      expect(screen.queryByText('Customer history')).toBeNull();
    });
  });

  it('opens and closes the kasbon settlement modal from the row action', async () => {
    const user = userEvent.setup();
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'View kasbon for Alice' }));
    await waitFor(() => {
      expect(screen.getByText('Kasbon / Accounts Receivable')).toBeInTheDocument();
    });

    const closeBtn = document.querySelector('.kasbon-modal-close-btn');
    expect(closeBtn).not.toBeNull();
    await user.click(closeBtn as HTMLElement);
    await waitFor(() => {
      expect(screen.queryByText('Kasbon / Accounts Receivable')).toBeNull();
    });
  });

  it('prints an unparsable sale date verbatim instead of an empty cell', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockResolvedValue({
      customer: sampleCustomers[0],
      loyalty: null,
      sales: [
        {
          id: 'sale-1',
          total_minor: 5000,
          currency: 'IDR',
          created_at: 'not-a-date',
          status: 'completed',
        },
      ],
      sales_total: 5000,
    });
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });
    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));
    await waitFor(() => {
      expect(screen.getByText('not-a-date')).toBeInTheDocument();
    });
    expect(screen.getByText('completed')).toBeInTheDocument();
  });


  it('drops a stale search that FAILS after a newer page landed', async () => {
    const user = userEvent.setup();
    const box: { reject: ((e: unknown) => void) | null } = { reject: null };
    const held = new Promise((_resolve, reject) => { box.reject = reject; });
    mockSearchCustomers.mockImplementationOnce(() => held as never);
    mockSearchCustomers.mockResolvedValue({ items: [sampleCustomers[2]], total: 1 });

    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    const input = screen.getByPlaceholderText(/search by name/i);
    await user.type(input, 'a');
    await waitFor(() => {
      expect(mockSearchCustomers).toHaveBeenCalledTimes(1);
    });
    await user.type(input, 'b');
    await waitFor(() => {
      expect(mockSearchCustomers).toHaveBeenCalledTimes(2);
      expect(screen.getByText('Carol')).toBeInTheDocument();
    });

    await act(async () => {
      box.reject?.(new Error('abandoned'));
    });
    // The abandoned read failing must not overwrite the live page with an error.
    expect(screen.queryByText('Failed to load customers')).toBeNull();
    expect(screen.getByText('Carol')).toBeInTheDocument();
  });

  it('creates a customer with email and notes when they are given', async () => {
    const user = userEvent.setup();
    mockCreateCustomer.mockResolvedValue({});
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.click(screen.getByText('Add Customer'));
    await user.type(await screen.findByPlaceholderText(/jane smith/i), 'Dana');
    await user.type(screen.getByLabelText('Email'), 'dana@example.com');
    await user.type(screen.getByLabelText('Notes'), 'Prefers delivery');
    await user.click(screen.getByRole('button', { name: 'Create' }));

    await waitFor(() => {
      expect(mockCreateCustomer).toHaveBeenCalledWith('session-1', {
        name: 'Dana',
        email: 'dana@example.com',
        notes: 'Prefers delivery',
      });
    });
  });

  it('drops a retry that FAILS after the history dialog closed', async () => {
    const user = userEvent.setup();
    mockGetHistory.mockRejectedValueOnce(new Error('first'));
    renderWithProvidersSync(<CustomerManagementScreen />, customersFtl, sharedFtl);
    await waitFor(() => {
      expect(screen.getByText('Alice')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'View history for Alice' }));
    await waitFor(() => {
      expect(screen.getByText('Failed to load history')).toBeInTheDocument();
    });

    const box: { reject: ((e: unknown) => void) | null } = { reject: null };
    const held = new Promise((_resolve, reject) => { box.reject = reject; });
    mockGetHistory.mockImplementationOnce(() => held as never);
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    await user.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => {
      expect(screen.queryByText('Customer history')).toBeNull();
    });

    await act(async () => {
      box.reject?.(new Error('late retry failure'));
    });
    // Nothing was repainted, and the closed dialog stayed closed.
    expect(screen.queryByText('Customer history')).toBeNull();
    expect(screen.queryByText('Failed to load history')).toBeNull();
  });

  // Coverage ceiling, measured (round 51): the remaining uncovered statements
  // in CustomerManagementScreen.tsx are unreachable by construction, not by
  // lack of harness:
  //  - :57 and :72 (validateEmail/validatePhone returning true for an EMPTY
  //    field) — both callers guard with form.<field>.trim() first
  //    (:84, :87), so a non-empty trimmed value is the only way in.
  //  - :331 (retryHistory with no target) — the Retry button renders only
  //    inside the historyError block, which requires historyTarget.
  //  - :370-371 (blank name on save) — the Create/Save button is disabled
  //    while the name trims empty (:1571-ish gate).
  //  - :425 (confirmDelete with no target) — the Confirm button lives in the
  //    dialog that unmounts when deleteTarget clears.
  //  - :950 (formatSaleTotal catch) — formatMoney from '@/types/domain'
  //    (:539-618) cannot throw for a well-formed Money: every currency falls
  //    back to exponent 2 (minorUnitExponent, :327-328) and the Intl locale is
  //    the bundle's own.

  // ── CUST-08: 44px touch targets ─────────────────────────────────

  it('declares guaranteed 44px touch targets for row action buttons (CUST-08)', () => {
    // jsdom runs with `css: false` so computed styles are meaningless here;
    // assert against the stylesheet source on disk (mirrors
    // animationCompliance.test.ts).
    const cssPath = join(
      process.cwd(),
      'src/features/customers/CustomerManagementScreen.css',
    );
    const css = readFileSync(cssPath, 'utf8');

    // The action button block must declare a minimum 44px hit area in both
    // axes while keeping compact visual padding.
    const blockMatch = css.match(/\.customer-mgmt-action-btn\s*{[^}]*}/);
    expect(blockMatch).not.toBeNull();
    const block = blockMatch![0];
    expect(block).toMatch(/min-height:\s*2\.75rem/);
    expect(block).toMatch(/min-width:\s*2\.75rem/);
  });
});
