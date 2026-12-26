import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import promotionsFtl from '@/locales/promotions.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import subscriptionFtl from '@/locales/subscription.ftl?raw';
import PromotionManagementScreen from '@/features/promotions/PromotionManagementScreen';

// ── Mocks ────────────────────────────────────────────────────────────

const mockListPromotions = vi.fn();
const mockCreatePromotion = vi.fn();
const mockUpdatePromotion = vi.fn();
const mockDeletePromotion = vi.fn();

vi.mock('@/api/promotions', () => ({
  listPromotions: (...args: unknown[]) => mockListPromotions(...args),
  createPromotion: (...args: unknown[]) => mockCreatePromotion(...args),
  updatePromotion: (...args: unknown[]) => mockUpdatePromotion(...args),
  deletePromotion: (...args: unknown[]) => mockDeletePromotion(...args),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-1', activeWorkspace: null, logout: vi.fn() }),
}));

// The §B administrative gate is read through a hoisted flag: the suite never
// mocked the context, so the locked branch was unreachable.
const { adminGate } = vi.hoisted(() => ({ adminGate: { locked: false } }));
vi.mock('@/contexts/SubscriptionContext', () => ({
  useAdminGate: () => ({ locked: adminGate.locked, state: 'active' }),
}));

// ── Helpers ───────────────────────────────────────────────────────────

function makePromo(overrides: Record<string, unknown> = {}) {
  return {
    id: 'promo-1',
    name: 'Summer Sale',
    description: 'Summer discount',
    promo_type: 'percentage',
    value_minor: 10,
    min_qty: null,
    trigger_sku: null,
    reward_sku: null,
    reward_qty: null,
    starts_at: '2025-07-01T00:00:00.000Z',
    ends_at: '2025-08-31T00:00:00.000Z',
    min_order_minor: 0,
    category_id: null,
    active: true,
    created_at: '2025-06-01T00:00:00.000Z',
    updated_at: '2025-06-01T00:00:00.000Z',
    ...overrides,
  };
}

function renderScreen() {
  return renderWithFluentSync(<ToastProvider><PromotionManagementScreen /></ToastProvider>, promotionsFtl, sharedFtl, subscriptionFtl);
}

// ── Tests ─────────────────────────────────────────────────────────────

describe('PromotionManagementScreen', () => {
  beforeEach(() => {
    mockListPromotions.mockReset();
    mockCreatePromotion.mockReset();
    mockUpdatePromotion.mockReset();
    mockDeletePromotion.mockReset();
  });

  // A rejected listPromotions used to be reported only by an auto-dismissing
  // toast, so the render fell through to the empty state and claimed there are
  // no promotions — which reads as "nothing is discounted right now" on the
  // screen that decides what customers are charged.
  it('reports a failed promotion read instead of claiming there are none', async () => {
    mockListPromotions.mockRejectedValue(new Error('Server offline'));
    renderScreen();

    await waitFor(() => {
      expect(document.querySelector('.promo-mgmt-load-error')).toBeTruthy();
    });
    expect(screen.queryByText(/no promotions/i)).toBeNull();
    expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
  });

  it('renders the title', async () => {
    mockListPromotions.mockResolvedValue([makePromo()]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Promotions')).toBeTruthy();
    });
  });

  it('renders the Add Promotion button', async () => {
    mockListPromotions.mockResolvedValue([makePromo()]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Add Promotion')).toBeTruthy();
    });
  });

  it('shows loading skeleton while fetching promotions', () => {
    mockListPromotions.mockImplementation(() => new Promise(() => {}));
    renderScreen();

    expect(document.querySelector('.promo-mgmt-loading-skeleton')).toBeTruthy();
    expect(screen.queryByText('Loading…')).toBeNull();
  });

  it('shows empty state when no promotions', async () => {
    mockListPromotions.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No promotions yet.')).toBeTruthy();
    });
  });

  it('renders a table with promotions', async () => {
    mockListPromotions.mockResolvedValue([
      makePromo({ id: 'p1', name: 'Summer Sale', promo_type: 'percentage' }),
      makePromo({ id: 'p2', name: 'Winter Deal', promo_type: 'fixed_amount', value_minor: 500 }),
    ]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Summer Sale')).toBeTruthy();
      expect(screen.getByText('Winter Deal')).toBeTruthy();
    });

    // Table headers
    expect(screen.getByText('Name')).toBeTruthy();
    expect(screen.getByText('Type')).toBeTruthy();
    expect(screen.getByText('Value')).toBeTruthy();
    expect(screen.getByText('Active')).toBeTruthy();
  });

  it('shows promotion type labels via Fluent', async () => {
    mockListPromotions.mockResolvedValue([makePromo({ promo_type: 'percentage', value_minor: 15 })]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Percentage')).toBeTruthy();
      // 15% for percentage type
      expect(screen.getByText('15%')).toBeTruthy();
    });
  });

  it('shows fixed amount value formatted as currency', async () => {
    mockListPromotions.mockResolvedValue([makePromo({ promo_type: 'fixed_amount', value_minor: 5000 })]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Fixed Amount')).toBeTruthy();
      // The store currency for this file is mocked to USD (see the CurrencyContext
      // mock at the end of the file). This used to read 'Rp 5,000' because the screen
      // hardcoded IDR; 5000 minor units of USD is $50.00.
      expect(screen.getByText('$ 50.00')).toBeTruthy();
    });
  });

  it('shows buy_x_get_y reward discount as percentage', async () => {
    mockListPromotions.mockResolvedValue([makePromo({ promo_type: 'buy_x_get_y', value_minor: 100 })]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Buy X Get Y')).toBeTruthy();
      expect(screen.getByText('100%')).toBeTruthy();
    });
  });

  it('has an active toggle checkbox per row', async () => {
    mockListPromotions.mockResolvedValue([makePromo({ active: true })]);
    renderScreen();

    await waitFor(() => {
      const checkbox = document.querySelector('input[type="checkbox"]') as HTMLElement as HTMLInputElement | null;
      expect(checkbox).toBeTruthy();
      expect(checkbox!.checked).toBe(true);
    });
  });

  it('opens the add modal when Add Promotion is clicked', async () => {
    mockListPromotions.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No promotions yet.')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));

    await waitFor(() => {
      // Modal form fields should be visible
      expect(screen.getByText('Value')).toBeTruthy();
      expect(screen.getByText('Cancel')).toBeTruthy();
      expect(screen.getByText('Save')).toBeTruthy();
    });
  });

  it('rejects fractional value input instead of truncating it', async () => {
    mockListPromotions.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No promotions yet.')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));

    const valueInput = await screen.findByLabelText('Value') as HTMLInputElement;
    await user.clear(valueInput);
    await user.type(valueInput, '12.5');

    // Fractional keystrokes are ignored — the field must not silently
    // truncate 12.5 to 12 via parseInt.
    expect(valueInput.value).toBe('12');
  });

  it('disables Save when value is invalid (0 or > 100 for percentage)', async () => {
    mockListPromotions.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No promotions yet.')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));

    const nameInput = (await screen.findByLabelText('Name')) as HTMLInputElement;
    await user.type(nameInput, 'Test Promo');

    const valueInput = (await screen.findByLabelText('Value')) as HTMLInputElement;
    const saveBtn = screen.getByText('Save').closest('button')!;

    // Starts enabled because default value is 10
    expect(saveBtn).not.toBeDisabled();

    // 0 is invalid for percentage (1..=100 required)
    await user.clear(valueInput);
    await user.type(valueInput, '0');
    expect(saveBtn).toBeDisabled();

    // > 100 is invalid for percentage
    await user.clear(valueInput);
    await user.type(valueInput, '150');
    expect(saveBtn).toBeDisabled();

    // 25 is valid
    await user.clear(valueInput);
    await user.type(valueInput, '25');
    expect(saveBtn).not.toBeDisabled();
  });

  it('closes the add modal with Cancel', async () => {
    mockListPromotions.mockResolvedValue([]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No promotions yet.')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));

    await waitFor(() => {
      expect(screen.getByText('Cancel')).toBeTruthy();
    });

    await user.click(screen.getByText('Cancel'));

    await waitFor(() => {
      // Modal should close
      expect(screen.queryByText('Cancel')).toBeNull();
    });
  });

  it('opens the delete confirm modal when Delete is clicked', async () => {
    mockListPromotions.mockResolvedValue([makePromo({ name: 'To Delete' })]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Delete Promotion')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Delete Promotion'));

    await waitFor(() => {
      // Delete confirm modal should appear
      expect(screen.getByText(/Are you sure/)).toBeTruthy();
    });
  });

  it('closes delete confirm with Cancel', async () => {
    mockListPromotions.mockResolvedValue([makePromo({ name: 'Temp' })]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Delete Promotion')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Delete Promotion'));

    await waitFor(() => {
      expect(screen.getByText(/Are you sure/)).toBeTruthy();
    });

    // Click Cancel in the delete modal
    const cancelBtns = screen.getAllByText('Cancel');
    await user.click(cancelBtns[0]!);

    await waitFor(() => {
      expect(screen.queryByText(/Are you sure/)).toBeNull();
    });
  });

  it('has Edit buttons per row', async () => {
    mockListPromotions.mockResolvedValue([makePromo()]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Edit Promotion')).toBeTruthy();
    });
  });

  it('has Delete buttons per row', async () => {
    mockListPromotions.mockResolvedValue([makePromo()]);
    renderScreen();

    await waitFor(() => {
      const deleteBtns = screen.getAllByText('Delete Promotion');
      expect(deleteBtns.length).toBe(1);
    });
  });

  it('opens the edit modal with pre-filled data', async () => {
    mockListPromotions.mockResolvedValue([makePromo({ name: 'Summer Sale', promo_type: 'percentage', value_minor: 15 })]);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Summer Sale')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Edit Promotion'));

    await waitFor(() => {
      // Edit modal should show form fields (scope within modal since "Value" also appears in table header)
      const modal = document.querySelector('.promo-mgmt-overlay');
      expect(modal).toBeTruthy();
      expect(modal!.querySelector('input[aria-label="Name"]')).toBeTruthy();
      expect(modal!.querySelector('input[aria-label="Value"]')).toBeTruthy();
    });
  });

  it('calls createPromotion when saving a new promo', async () => {
    mockListPromotions.mockResolvedValueOnce([]);
    mockListPromotions.mockResolvedValueOnce([makePromo({ name: 'New Promo' })]);
    mockCreatePromotion.mockResolvedValue(makePromo({ name: 'New Promo' }));
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No promotions yet.')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));

    await waitFor(() => {
      expect(screen.getByText('Save')).toBeTruthy();
    });

    // Fill the name field via aria-label
    const nameInput = document.querySelector('input[aria-label="Name"]') as HTMLElement as HTMLInputElement | null;
    await user.type(nameInput!, 'New Promo');

    await user.click(screen.getByText('Save'));

    await waitFor(() => {
      expect(mockCreatePromotion).toHaveBeenCalled();
    });
  });

  // A second Save while the create is in flight must not create a SECOND promotion.
  //
  // WHY THIS IS A TEST AND NOT A FIX: the server here is DEFENCELESS, unlike the
  // ShiftBar pair (rounds 136-137), where core refused the replay. Bridge
  // `create_promotion_scoped` mints a FRESH `uuid::Uuid::now_v7()` on every call
  // (crates/kasirmu-bridge/src/promotions.rs:128) and core INSERTs unconditionally
  // (crates/kasirmu-core/src/db/promotions.rs:133) -- there is NO unique constraint on
  // `name`, so two calls store TWO live promotions, both applied at the till. The only
  // thing preventing that is the `loading={saving}` prop on one Button
  // (PromotionManagementScreen.tsx:430), which makes Button compute isDisabled.
  //
  // MEASURED that it holds, and KILL-TESTED that it is load-bearing: removing
  // `loading={saving}` makes this case red with `expected 2 to be 1`. So the defect is
  // NOT present -- what was missing is anything that would notice its absence. A guard
  // that exists only as a prop, with no test naming it, is one edit from gone.
  it('creates only one promotion for a double Save while the first is in flight', async () => {
    mockListPromotions.mockResolvedValue([]);
    let releaseCreate: ((v: unknown) => void) | undefined;
    const heldCreate = new Promise((resolve) => { releaseCreate = resolve; });
    mockCreatePromotion.mockImplementation(() => heldCreate as never);
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('No promotions yet.')).toBeTruthy();
    });

    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));
    await waitFor(() => {
      expect(screen.getByText('Save')).toBeTruthy();
    });

    const nameInput = document.querySelector('input[aria-label="Name"]') as HTMLInputElement | null;
    await user.type(nameInput!, 'Double Promo');

    // fireEvent, NOT user.click: userEvent awaits its own act(), which flushes the
    // pending promise chain, so the first create would already have settled and the two
    // saves would never overlap. The false green this cost rounds 136 and 137.
    const saveBtn = screen.getByText('Save').closest('button')!;
    fireEvent.click(saveBtn);
    // The guard is the BUTTON, not the handler: `loading={saving}` makes Button compute
    // isDisabled (components/Button.tsx:72), so the second click is refused by the DOM.
    // KILL-TESTED: removing that one prop re-sends the create and this case goes red.
    // Assert the mechanism explicitly so a future edit that drops the prop fails HERE
    // rather than silently shipping two identical discounts.
    expect(saveBtn).toBeDisabled();
    fireEvent.click(saveBtn);

    expect(
      mockCreatePromotion.mock.calls.length,
      'a second Save re-sent the create while the first was in flight; the bridge mints ' +
        'a new UUID per call, so this stores TWO promotions with the same name',
    ).toBe(1);

    releaseCreate?.(makePromo({ name: 'Double Promo' }));
    await waitFor(() => {
      expect(mockCreatePromotion).toHaveBeenCalledTimes(1);
    });
  });

  it('toggles active status via checkbox', async () => {
    mockListPromotions.mockResolvedValueOnce([makePromo({ active: true })]);
    mockListPromotions.mockResolvedValueOnce([makePromo({ active: false })]);
    mockUpdatePromotion.mockResolvedValue(makePromo({ active: false }));
    renderScreen();

    await waitFor(() => {
      expect(screen.getByText('Summer Sale')).toBeTruthy();
    });

    const user = userEvent.setup();
    const checkbox = document.querySelector('input[type="checkbox"]') as HTMLElement as HTMLInputElement | null;
    expect(checkbox!.checked).toBe(true);

    await user.click(checkbox!);

    await waitFor(() => {
      expect(mockUpdatePromotion).toHaveBeenCalled();
    });
  });
});


// ── PROMO-FIXED-AMOUNT-MINOR-UNIT-01 ────────────────────────────────────────
// A fixed-amount promotion's `value_minor` is MONEY (crates/kasirmu-core/src/promotion.rs
// gives FixedAmount no percentage validation; the engine caps it against the base at
// promotion_engine.rs:152), but this screen rendered it with a HARDCODED 'IDR' and took
// it — and the always-money minimum order — as raw minor units in a bare number input.
// On a USD store a $5.00 promotion displayed as 'Rp 5,00', and an operator entering 5
// meant $0.05. The percentage path is correct and keeps its whole-number rule.
// Deterministic currency: the real provider reads the default over IPC on mount, which
// lands mid-test and would race the fallback (measured: the form rendered 'Value (IDR)'
// a few ticks after a 'USD' fallback was supplied). This screen asks the context for one
// value, so the mock fixes exactly that value and nothing else.
vi.mock('@/contexts/CurrencyContext', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    useOptionalCurrency: () => ({ currency: 'USD', setCurrency: vi.fn(), refresh: vi.fn(), loading: false }),
  };
});

function renderScreenIn() {
  return renderWithFluentSync(
    <ToastProvider>
      <PromotionManagementScreen />
    </ToastProvider>,
    promotionsFtl,
    sharedFtl,
  );
}

describe('PromotionManagementScreen — fixed-amount money in the store currency', () => {
  beforeEach(() => {
    mockListPromotions.mockReset();
    mockCreatePromotion.mockReset();
    mockUpdatePromotion.mockReset();
    mockDeletePromotion.mockReset();
  });

  it('lists a fixed-amount discount in the store currency, not a hardcoded one', async () => {
    mockListPromotions.mockResolvedValue([
      makePromo({ promo_type: 'fixed_amount', value_minor: 500 }),
    ]);
    renderScreenIn();

    await waitFor(() => expect(screen.getByText('Fixed Amount')).toBeTruthy());
    // $5.00 in the store's own currency — never the rupiah symbol on a dollar store.
    expect(screen.getByText(/\$\s*5[.,]00/)).toBeTruthy();
    expect(screen.queryByText(/Rp/)).toBeNull();
  });

  it('names the unit of each money field in the form', async () => {
    mockListPromotions.mockResolvedValue([]);
    renderScreenIn();

    await waitFor(() => expect(screen.getByText('No promotions yet.')).toBeTruthy());
    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));

    // The value field is a PERCENT until the type says otherwise, so it must not
    // claim a currency; the minimum order is always money and must say which.
    expect(await screen.findByLabelText('Value')).toBeTruthy();
    expect(screen.getByLabelText('Min Order (USD)')).toBeTruthy();

    fireEvent.change(screen.getByLabelText('Type'), { target: { value: 'fixed_amount' } });

    // Now the value is an amount of money, and the label has to say so — this is the
    // field that used to take a bare minor-unit count under the label "Value".
    expect(await screen.findByLabelText('Value (USD)')).toBeTruthy();
  });

  it('takes a fixed-amount discount in human units and sends minor units', async () => {
    mockListPromotions.mockResolvedValue([]);
    mockCreatePromotion.mockResolvedValue({ id: 'new' });
    renderScreenIn();

    await waitFor(() => expect(screen.getByText('No promotions yet.')).toBeTruthy());
    const user = userEvent.setup();
    await user.click(screen.getByText('Add Promotion'));

    await user.type(await screen.findByLabelText('Name'), 'Five off');
    fireEvent.change(screen.getByLabelText('Type'), { target: { value: 'fixed_amount' } });

    const valueInput = (await screen.findByLabelText('Value (USD)')) as HTMLInputElement;
    await user.clear(valueInput);
    await user.type(valueInput, '7.50');
    const minOrder = screen.getByLabelText('Min Order (USD)') as HTMLInputElement;
    await user.clear(minOrder);
    await user.type(minOrder, '25.50');

    const save = screen.getByText('Save').closest('button')!;
    expect(save).not.toBeDisabled();
    await user.click(save);

    await waitFor(() => expect(mockCreatePromotion).toHaveBeenCalled());
    expect(mockCreatePromotion).toHaveBeenCalledWith(
      'tok-1',
      expect.objectContaining({ promo_type: 'fixed_amount', value_minor: 750, min_order_minor: 2550 }),
    );
  });
});



// ── Coverage ceiling, measured (2026-12-26) ──────────────────────────
// PromotionManagementScreen.tsx is at 149/152 statements, 48/48 functions and
// 117/137 branches over this file. The three statements left cannot be reached
// from the UI:
//   :218-219  handleSave's entry guards — the Save button is disabled on the
//             same two predicates (blank name, invalid value), so React never
//             delivers the click.
//   :253      confirmDelete's !deleteTarget guard — the Delete button it is
//             bound to only renders inside (deleteExit.shouldRender && deleteTarget).
// ─────────────────────────────────────────────────────────────────────
// ── The write half, the buy-x-get-y form and the gate ────────────────
describe('PromotionManagementScreen — edits, deletes, toggles and the gate', () => {
  beforeEach(() => {
    adminGate.locked = false;
    mockListPromotions.mockReset();
    mockCreatePromotion.mockReset();
    mockUpdatePromotion.mockReset();
    mockDeletePromotion.mockReset();
  });
  afterEach(() => { adminGate.locked = false; });

  async function openWith(promos: unknown[]) {
    mockListPromotions.mockResolvedValue(promos);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Promotions')).toBeTruthy());
    await waitFor(() => expect(mockListPromotions).toHaveBeenCalled());
    return mockListPromotions;
  }

  it('locks the whole screen behind the §B administrative gate', () => {
    adminGate.locked = true;
    renderScreen();

    expect(screen.getByText('Administrative features locked')).toBeInTheDocument();
    expect(screen.queryByText('Add Promotion')).toBeNull();
    expect(mockListPromotions).not.toHaveBeenCalled();
  });

  it('saves an edit through updatePromotion and then re-reads the list', async () => {
    const list = await openWith([makePromo({ id: 'p-9', name: 'Summer Sale' })]);
    mockUpdatePromotion.mockResolvedValue(undefined);
    list.mockResolvedValue([makePromo({ id: 'p-9', name: 'Autumn Sale' })]);

    await userEvent.click(screen.getByRole('button', { name: 'Edit Summer Sale' }));
    const name = await screen.findByLabelText('Name');
    await userEvent.clear(name);
    await userEvent.type(name, 'Autumn Sale');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(mockUpdatePromotion).toHaveBeenCalledTimes(1));
    const [token, saved] = mockUpdatePromotion.mock.calls[0] as [string, Record<string, unknown>];
    expect(token).toBe('tok-1');
    expect(saved['id']).toBe('p-9');
    expect(saved['name']).toBe('Autumn Sale');
    await waitFor(() => expect(screen.getByText('Autumn Sale')).toBeInTheDocument());
    expect(mockCreatePromotion).not.toHaveBeenCalled();
  });

  it('reports a refused save and keeps the modal open', async () => {
    await openWith([makePromo({ id: 'p-1', name: 'Summer Sale' })]);
    mockUpdatePromotion.mockRejectedValue('PROMO_NAME_TAKEN');

    await userEvent.click(screen.getByRole('button', { name: 'Edit Summer Sale' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Save' }));

    expect(await screen.findByText('Failed to save promotion')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeInTheDocument();
  });

  it('deletes the promotion it asked about and re-reads the list', async () => {
    const list = await openWith([makePromo({ id: 'p-1', name: 'Summer Sale' })]);
    mockDeletePromotion.mockResolvedValue(undefined);
    list.mockResolvedValue([]);

    await userEvent.click(screen.getByRole('button', { name: 'Delete Summer Sale' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));

    await waitFor(() => expect(mockDeletePromotion).toHaveBeenCalledWith('tok-1', 'p-1'));
    await waitFor(() => expect(screen.getByText('No promotions yet.')).toBeInTheDocument());
  });

  it('reports a refused delete and keeps the row', async () => {
    await openWith([makePromo({ id: 'p-1', name: 'Summer Sale' })]);
    mockDeletePromotion.mockRejectedValue(new Error('locked row'));

    await userEvent.click(screen.getByRole('button', { name: 'Delete Summer Sale' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Delete' }));

    expect(await screen.findByText('Failed to delete promotion')).toBeInTheDocument();
    expect(screen.getByText('Summer Sale')).toBeInTheDocument();
  });

  it('reports a refused toggle and leaves the checkbox as it was', async () => {
    await openWith([makePromo({ id: 'p-1', name: 'Summer Sale', active: true })]);
    mockUpdatePromotion.mockRejectedValue(new Error('nope'));

    // The aria-label sits on the wrapping <label>, not the input, so the
    // checkbox is reached by role (it is the only one in the list view).
    await userEvent.click(screen.getByRole('checkbox'));

    expect(await screen.findByText('Failed to toggle promotion')).toBeInTheDocument();
    expect((screen.getByRole('checkbox') as HTMLInputElement).checked).toBe(true);
  });

  it('saves every buy-x-get-y field, refusing fractional quantities', async () => {
    await openWith([]);
    mockCreatePromotion.mockResolvedValue(undefined);

    await userEvent.click(screen.getByText('Add Promotion'));
    const name = await screen.findByLabelText('Name');
    await userEvent.type(name, 'Buy 2 Get 1');
    await userEvent.selectOptions(screen.getByLabelText('Type'), 'buy_x_get_y');

    const minQty = screen.getByLabelText('Min Qty');
    await userEvent.type(minQty, '2');
    // A fractional quantity is ignored outright, not truncated.
    fireEvent.change(minQty, { target: { value: '2.5' } });
    expect(minQty).toHaveValue(2);
    await userEvent.type(screen.getByLabelText('Trigger SKU'), 'COFFEE');
    await userEvent.type(screen.getByLabelText('Reward SKU'), 'TEA');
    await userEvent.type(screen.getByLabelText('Reward Qty'), '1');
    fireEvent.change(screen.getByLabelText('Reward Qty'), { target: { value: '1.5' } });
    expect(screen.getByLabelText('Reward Qty')).toHaveValue(1);
    fireEvent.change(screen.getByLabelText('Starts At'), { target: { value: '2026-03-01T09:30' } });
    fireEvent.change(screen.getByLabelText('Ends At'), { target: { value: '2026-03-31T18:00' } });
    await userEvent.type(screen.getByLabelText('Category'), 'cat-7');

    await userEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(mockCreatePromotion).toHaveBeenCalledTimes(1));
    const [, args] = mockCreatePromotion.mock.calls[0] as [string, Record<string, unknown>];
    expect(args).toMatchObject({
      name: 'Buy 2 Get 1',
      promo_type: 'buy_x_get_y',
      min_qty: 2,
      trigger_sku: 'COFFEE',
      reward_sku: 'TEA',
      reward_qty: 1,
      category_id: 'cat-7',
    });
    // The datetime-local inputs are stored as ISO instants, not as their local text.
    expect(args['starts_at']).toBe(new Date('2026-03-01T09:30').toISOString());
    expect(args['ends_at']).toBe(new Date('2026-03-31T18:00').toISOString());
  });

  it('shows an unreadable date raw and seeds the editor from its text', async () => {
    await openWith([makePromo({ id: 'p-1', name: 'Broken Date', starts_at: 'not-a-date', ends_at: null })]);

    // The list prints the stored string rather than an Invalid Date.
    expect(screen.getByText('not-a-date')).toBeInTheDocument();
    expect(screen.getAllByText('\u2014').length).toBeGreaterThan(0);

    await userEvent.click(screen.getByRole('button', { name: 'Edit Broken Date' }));
    const startsAt = await screen.findByLabelText('Starts At') as HTMLInputElement;
    // toDatetimeLocalValue returns the first 16 characters for an unparsable
    // stamp, but a datetime-local input refuses the text and normalizes to ''.
    expect(startsAt.value).toBe('');
  });
});
