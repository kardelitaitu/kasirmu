import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, renderHook, screen, waitFor, within } from '@testing-library/react';
import { useCartTax } from '@/hooks/useCartTax';
import { invalidateCartTaxCache } from '@/hooks/useCartTax';
import userEvent from '@testing-library/user-event';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import {
  assertAllInvokesHandled,
  recordUnmatchedInvoke,
  resetUnmatchedInvokes,
} from '@/__tests__/test-utils/invokeCoverage';
import { ToastProvider } from '@/components/Toast';
import taxFtl from '@/locales/tax.ftl?raw';
import TaxConfigurationScreen from '@/features/tax/TaxConfigurationScreen';

const SAMPLE_TAX_RATES = [
  { id: 'tax-1', name: 'Sales Tax', rate_bps: 825, is_default: true, display_rate: '8.25%', is_inclusive: false, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', scope: { scope: 'location', legalEntityId: null, locationId: 'loc-1' }, window: { effectiveFrom: '2026-01-01', effectiveTo: null } },
  { id: 'tax-2', name: 'VAT', rate_bps: 2000, is_default: false, display_rate: '20%', is_inclusive: true, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z', scope: null, window: null },
];

const SAMPLE_CATEGORIES = [
  { id: 'cat-1', name: 'Food', colour: '#f97316', icon: 'food' },
  { id: 'cat-2', name: 'Drinks', colour: '#3b82f6', icon: 'drink' },
];

const SAMPLE_CAT_TAX_RATES = [
  { category_id: 'cat-1', tax_rate_ids: ['tax-1'] },
];

const { invokeMock, setRoundingModesMock, getRoundingModesMock } = vi.hoisted(() => {
  // Hoisted closure state: the invokeMock implementation (defined in
  // beforeEach, after this runs) must read what tests stage, so the
  // variable lives HERE and both directions go through accessors.
  let roundingModesMock: Record<string, string | null> = {};
  return {
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    invokeMock: vi.fn() as any,
    setRoundingModesMock: (v: Record<string, string | null>) => {
      roundingModesMock = v;
    },
    getRoundingModesMock: () => roundingModesMock,
  };
});

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}));

beforeEach(() => {
  invokeMock.mockClear();
  resetUnmatchedInvokes();
  setRoundingModesMock({});
  invokeMock.mockImplementation((cmd: string) => {
    if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
    if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
    if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
    if (cmd === 'create_tax_rate_scoped') return Promise.resolve({ ...SAMPLE_TAX_RATES[0], name: 'New Tax' });
    if (cmd === 'update_tax_rate_scoped') return Promise.resolve(SAMPLE_TAX_RATES[0]);
    if (cmd === 'delete_tax_rate_scoped') return Promise.resolve(undefined);
    if (cmd === 'get_tax_rate_dependency_counts_scoped') return Promise.resolve({ products: 0, categories: 0, sale_lines: 0 });
    if (cmd === 'set_category_tax_rates_scoped') return Promise.resolve(undefined);
    if (cmd === 'list_tax_rate_rounding_modes_scoped') {
      return Promise.resolve(getRoundingModesMock());
    }
    recordUnmatchedInvoke(cmd);
    return Promise.reject(new Error(`Unknown command: ${cmd}`));
  });
});

afterEach(() => assertAllInvokesHandled('TaxConfigurationScreen'));

// skipcq: JS-0067 -- ES module scope, not the global scope
async function waitForTable() {
  // The tax rates table has exact aria-label "Tax rates" (from Fluent key tax-config-table-aria).
  // The category table has "Category tax rates" — don't match that one.
  await screen.findByRole('table', { name: 'Tax rates' });
}

describe('TaxConfigurationScreen', () => {
  it('renders title', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    expect(screen.getByRole('heading', { name: /tax configuration/i })).toBeInTheDocument();
  });

  it('shows loading skeleton while fetching tax rates', async () => {
    invokeMock.mockImplementation(() => new Promise(() => undefined));
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    expect(document.querySelector('.tax-config-loading-skeleton')).toBeInTheDocument();
    expect(screen.queryByText(/loading tax rates/i)).not.toBeInTheDocument();
  });

  it('renders tax rate rows', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    // Use getAllByText — 'Sales Tax' appears in both the table and category badges
    expect(screen.getAllByText('Sales Tax').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText('VAT')).toBeInTheDocument();
    expect(screen.getByText('8.25%')).toBeInTheDocument();
    expect(screen.getByText('20%')).toBeInTheDocument();
  });

  it('shows default badge for default tax rate', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    // Sales Tax is default, VAT is not
    const defaultBadges = screen.getAllByText('Default');
    expect(defaultBadges.length).toBeGreaterThanOrEqual(1);
  });

  it('shows the scope provenance badge for a location-scoped rate', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    // Sales Tax carries scope { location, loc-1 } from the side-channel join.
    expect(screen.getByText('Location · loc-1')).toBeInTheDocument();
  });

  it('shows the Global badge when the scope entry is absent', async () => {
    // A null scope entry is the tenant-global tier — the resolver walk ends
    // there, so the badge must say Global, not hide the row's provenance.
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    expect(screen.getByText('Global')).toBeInTheDocument();
  });

  it('shows empty state when no tax rates exist', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve([]);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve([]);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve([]);
      return Promise.resolve([]);
    });
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitFor(() => {
      expect(screen.getByText(/no tax rates configured/i)).toBeInTheDocument();
    });
  });

  it('opens add modal when Add Tax Rate is clicked', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const dialog = screen.getByRole('dialog');
    expect(dialog).toBeInTheDocument();
    expect(within(dialog).getByText('Tax Name')).toBeInTheDocument();
    // Rate label has exact text 'Rate (%)' — avoid partial match which could
    // also match the hint text 'Enter rate in basis points...'
    expect(within(dialog).getByText('Rate (%)')).toBeInTheDocument();
  });

  // ── New edge-case tests ─────────────────────────────────────────

  it('opens edit modal pre-filled when Edit is clicked', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // 'Sales Tax' appears in both the rate table and category badges,
    // so use getAllByText and scope to the first matching row
    const salesTaxCells = screen.getAllByText('Sales Tax');
    // The first occurrence is in the rate table (row with 8.25%)
    const salesTaxRow = salesTaxCells[0]!.closest('tr')!;
    const editBtn = within(salesTaxRow).getByRole('button', { name: /edit/i });
    await userEvent.click(editBtn);

    const dialog = screen.getByRole('dialog');
    expect(dialog).toBeInTheDocument();

    // Modal should have the tax name input pre-filled
    const nameInput = within(dialog).getByDisplayValue('Sales Tax');
    expect(nameInput).toBeInTheDocument();
    // F1: window + scope fields seeded from the joined DTO
    expect(within(dialog).getByLabelText('Effective from')).toHaveValue('2026-01-01');
    expect(within(dialog).getByLabelText('Legal entity id')).toHaveValue('');
    expect(within(dialog).getByLabelText('Location id')).toHaveValue('loc-1');
  });

  it('sends scope and window args through the scoped create command', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));

    await userEvent.type(screen.getByLabelText('Tax Name'), 'Room Tax');
    await userEvent.type(screen.getByLabelText('Rate (%)'), '500');
    await userEvent.type(screen.getByLabelText('Location id'), 'loc-1');
    await userEvent.type(screen.getByLabelText('Effective from'), '2026-10-01');
    await userEvent.type(screen.getByLabelText('Effective to (exclusive)'), '2027-10-01');
    await userEvent.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('create_tax_rate_scoped', expect.objectContaining({
        args: expect.objectContaining({
          name: 'Room Tax',
          rateBps: 500,
          locationId: 'loc-1',
          effectiveFrom: '2026-10-01',
          effectiveTo: '2027-10-01',
        }),
      }));
    });
  });

  it('creates a tax rate once for a double click while the first is in flight', async () => {
    // `tax_rates` has only `id TEXT PRIMARY KEY` -- minted per call -- and NO unique on
    // `name`, and `create_tax_rate` is a plain INSERT (db/tax/rates.rs:165-172). So the
    // replay is NOT refused: a double click stores TWO rates with the same name and rate,
    // both selectable and both applicable to categories, and nothing on screen distinguishes
    // them. That is the silent-duplication arm of the re-entry class, not the misreported
    // one, which is why the guard has to exist in the UI.
    let release: (() => void) | undefined;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_tax_rate_scoped') {
        return new Promise((resolve) => { release = () => resolve({ ...SAMPLE_TAX_RATES[0], name: 'Room Tax' }); });
      }
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      if (cmd === 'list_tax_rate_rounding_modes_scoped') return Promise.resolve(getRoundingModesMock());
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error('Unknown command: ' + cmd));
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));

    await userEvent.type(screen.getByLabelText('Tax Name'), 'Room Tax');
    await userEvent.type(screen.getByLabelText('Rate (%)'), '500');

    const saveBtn = screen.getByRole('button', { name: /save/i }) as HTMLButtonElement;
    // fireEvent inside one act(): userEvent awaits its own act(), which flushes the pending
    // chain so the first create would have settled and the clicks would never overlap. The
    // disabled flag React set is dropped for the second click so the ref is measured.
    await act(async () => {
      fireEvent.click(saveBtn);
      saveBtn.removeAttribute('disabled');
      fireEvent.click(saveBtn);
    });

    const creates = invokeMock.mock.calls.filter(([c]: unknown[]) => c === 'create_tax_rate_scoped');
    expect(
      creates.length,
      'a double click on Save created the tax rate twice; nothing in the schema refuses the ' +
        'replay, so the store now holds two indistinguishable rates',
    ).toBe(1);

    release?.();
  });

  it('moves the tier once when the ConfirmDialog is double-tapped', async () => {
    // The guard lives in `commitSave`, which `confirmTierMove` calls -- the checker only
    // reads a handler's own body, so this case is what proves the path is covered.
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // 'Sales Tax' is the location-scoped rate (loc-1); clear its location so it moves
    // to the tenant-global tier -- the exact condition handleSave keys on.
    const salesTaxCells = screen.getAllByText('Sales Tax');
    const salesTaxRow = salesTaxCells[0]!.closest('tr')!;
    await userEvent.click(within(salesTaxRow).getByRole('button', { name: /edit/i }));
    const modal = await screen.findByRole('dialog');
    const locInput = within(modal).getByLabelText('Location id');
    await userEvent.clear(locInput);

    // The popup's Save button is DISABLED while `saving` is true (round 188's fix), so a
    // plain userEvent.click can be swallowed by a stale disabled state. Dispatch a real
    // click and let the handler run.
    // The popup's Save is DISABLED while `saving` is true (round 188's fix); wait for it to
    // arm, then dispatch a real click so the handler runs once per tap.
    const saveBtn = within(modal).getByTestId('settings-popup-save');
    await waitFor(() => expect((saveBtn as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(saveBtn);

    // The tier-move consent is the dialog that appears AFTER this save and that has the
    // shared confirm control; the edit modal does not.
    let confirmBtn: HTMLElement | null = null;
    await waitFor(() => {
      confirmBtn = document.querySelector('[data-testid="confirm-dialog-confirm"]') as HTMLElement | null;
      expect(confirmBtn, 'no tier-move consent dialog opened').not.toBeNull();
    });
    // The tier-move consent's confirm control, now on screen.
    const consentConfirm = confirmBtn as unknown as HTMLElement;
    await act(async () => {
      fireEvent.click(consentConfirm);
      fireEvent.click(consentConfirm);
    });

    const calls = () => invokeMock.mock.calls.filter((c: unknown[]) =>
      c[0] === 'update_tax_rate_scoped' || c[0] === 'create_tax_rate_scoped');
    await waitFor(() => expect(calls().length).toBeGreaterThan(0));
    expect(calls().length, 'a double tap on the tier-move confirm wrote twice').toBe(1);
  });

  it('warns when editing changes the rate tier', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    const salesTaxRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    await userEvent.click(within(salesTaxRow).getByRole('button', { name: /edit/i }));

    const dialog = screen.getByRole('dialog');
    // F1 debt: tier move silently empties the vacated tier — warn on change.
    expect(within(dialog).queryByText(/leaves the vacated tier/i)).toBeNull();

    await userEvent.type(within(dialog).getByLabelText('Location id'), '-2');
    expect(within(dialog).getByText(/leaves the vacated tier/i)).toBeInTheDocument();
  });

  it('offers the replacement path when the delete guard refuses', async () => {
    // A3 guard: delete_tax_rate refuses with Validation when the rate is the
    // last row covering a live tier; the refusal dialog offers the remedy.
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    const salesTaxRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    await userEvent.click(within(salesTaxRow).getByRole('button', { name: /delete/i }));
    const confirm = await screen.findByRole('dialog', { name: /delete sales tax/i });
    // Queue the rejection only for the delete call — the initial list/counts
    // calls must still resolve for the screen to render.
    invokeMock.mockRejectedValueOnce({
      kind: 'invalid',
      message: 'location loc-1 needs a replacement rate first',
    });
    await userEvent.click(within(confirm).getByRole('button', { name: /delete/i }));

    // The refusal dialog names the rate and offers the remedy path.
    const refusal = await screen.findByRole('dialog', { name: /cannot delete sales tax/i });
    expect(within(refusal).getByText(/last rate covering its tier/i)).toBeInTheDocument();
    await userEvent.click(within(refusal).getByRole('button', { name: /create replacement/i }));

    // Remedy: the create modal opens for the replacement authoring.
    expect(await screen.findByText(/tax name/i)).toBeInTheDocument();
  });

  it('deletes a tax rate after confirming the destructive dialog', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // Find and click the Delete button for VAT (non-default)
    // 'VAT' appears in the rate table rows — scope to that table
    const vatRow = screen.getByText('VAT').closest('tr')!;
    const deleteBtn = within(vatRow).getByRole('button', { name: /delete/i });
    expect(deleteBtn).not.toBeDisabled();
    await userEvent.click(deleteBtn);

    // Confirmation dialog must appear and name the rate
    const confirm = await screen.findByRole('dialog', { name: /delete VAT/i });
    expect(within(confirm).getByText(/archive/i)).toBeInTheDocument();

    // Confirm the deletion — then the scoped delete command is invoked
    await userEvent.click(within(confirm).getByRole('button', { name: /delete/i }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('delete_tax_rate_scoped', expect.objectContaining({
        sessionToken: expect.any(String),
        id: 'tax-2',
      }));
    });
  });

  it('renders the category tax rates section', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // Category section heading
    expect(screen.getByText(/category tax rates/i)).toBeInTheDocument();
    expect(screen.getByText('Food')).toBeInTheDocument();
    expect(screen.getByText('Drinks')).toBeInTheDocument();
  });

  it('shows assigned tax rate badges in category section', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // Food category has Sales Tax (tax-1) assigned
    const foodRow = screen.getByText('Food').closest('tr')!;
    expect(within(foodRow).getByText('Sales Tax')).toBeInTheDocument();

    // Drinks category has no rates assigned
    const drinksRow = screen.getByText('Drinks').closest('tr')!;
    expect(within(drinksRow).getByText(/no rates assigned/i)).toBeInTheDocument();
  });

  it('assigns the category rates once when Save is double-tapped', async () => {
    // The write is DELETE-then-INSERT-OR-IGNORE over (category_id, tax_rate_id), so a replay
    // is harmless to the schema. What it costs is the shared state: two runs share one
    // savingCat, the first closes the modal and reloads, and the second reports
    // tax-config-cat-save-error over a save that landed.
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const foodRow = screen.getByText('Food').closest('tr')!;
    const editBtn = within(foodRow).getByRole('button', { name: /edit/i });
    await userEvent.click(editBtn);

    const dialog = await screen.findByRole('dialog');
    // The popup's Save is disabled until the assignment actually changes, so toggle one.
    const checks = within(dialog).getAllByRole('checkbox');
    await userEvent.click(checks[1]!);

    const save = within(dialog).getByTestId('settings-popup-save');
    await act(async () => {
      fireEvent.click(save);
      fireEvent.click(save);
    });

    const calls = () => invokeMock.mock.calls.filter((c: unknown[]) => c[0] === 'set_category_tax_rates_scoped');
    await waitFor(() => expect(calls().length).toBeGreaterThan(0));
    expect(calls().length, 'a double tap assigned the category rates twice').toBe(1);
  });

  it('disables the confirm button while deletion is in progress', async () => {
    // Make delete slow so we can see the pending state
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'delete_tax_rate_scoped') return new Promise(() => undefined);
      if (cmd === 'get_tax_rate_dependency_counts_scoped') return Promise.resolve({ products: 0, categories: 0, sale_lines: 0 });
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      return Promise.resolve([]);
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const vatRow = screen.getByText('VAT').closest('tr')!;
    const deleteBtn = within(vatRow).getByRole('button', { name: /delete/i });
    await userEvent.click(deleteBtn);

    // Confirmation dialog opens; confirm button is enabled
    const confirm = await screen.findByRole('dialog', { name: /delete VAT/i });
    const confirmBtn = within(confirm).getByRole('button', { name: /delete/i });
    await userEvent.click(confirmBtn);

    // Confirm button should be disabled (loading) while delete is in flight
    await waitFor(() => {
      expect(confirmBtn).toBeDisabled();
    });
  });

  it('shows a load-error state with retry when the initial fetch fails', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tax_rates_scoped') return Promise.reject(new Error('IPC unavailable'));
      return Promise.reject(new Error('IPC unavailable'));
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitFor(() => {
      expect(screen.getByRole('alert')).toBeInTheDocument();
    });
    expect(screen.getByText(/failed to load tax configuration/i)).toBeInTheDocument();

    // Retry re-attempts the load and recovers
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      return Promise.resolve([]);
    });
    await userEvent.click(screen.getByRole('button', { name: /retry/i }));
    await waitForTable();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('closes the add modal when Escape is pressed', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // Open add modal
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    expect(screen.getByRole('dialog')).toBeInTheDocument();

    // Press Escape
    await userEvent.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
  });

  it('handles save failure gracefully', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_tax_rate_scoped') return Promise.reject(new Error('DB error'));
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      return Promise.resolve([]);
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // Open add modal, fill form, and save
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const dialog = screen.getByRole('dialog');

    // Fill the name field
    const nameInput = within(dialog).getByRole('textbox', { name: /tax name/i });
    await userEvent.type(nameInput, 'New Tax');

    // Fill the rate field (type="number", role spinbutton) so save is enabled
    const rateInput = within(dialog).getByRole('spinbutton', { name: /rate/i });
    await userEvent.type(rateInput, '825');

    // Save and wait for error to be caught
    const saveBtn = within(dialog).getByRole('button', { name: /save/i });
    await userEvent.click(saveBtn);

    // Modal should stay open after failure and save should re-enable
    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
      expect(saveBtn).not.toBeDisabled();
    });
  });

  // ── TAX-03: dependency counts + archive blocking ─────────────────

  it('shows a blocked dialog when the rate is referenced by historical sales', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'get_tax_rate_dependency_counts_scoped') return Promise.resolve({ products: 1, categories: 1, sale_lines: 3 });
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      return Promise.resolve([]);
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const vatRow = screen.getByText('VAT').closest('tr')!;
    await userEvent.click(within(vatRow).getByRole('button', { name: /delete/i }));

    // Blocked dialog: title names the rate, message explains the sales reference
    const blocked = await screen.findByRole('dialog', { name: /cannot delete VAT/i });
    expect(within(blocked).getByText(/3 historical sale/i)).toBeInTheDocument();

    // Confirm button is disabled — archiving is blocked by the backend policy
    const confirmBtn = within(blocked).getByRole('button', { name: /delete/i });
    expect(confirmBtn).toBeDisabled();
  });

  it('shows dependency counts in the delete confirmation dialog', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'get_tax_rate_dependency_counts_scoped') return Promise.resolve({ products: 2, categories: 1, sale_lines: 0 });
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      return Promise.resolve([]);
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const vatRow = screen.getByText('VAT').closest('tr')!;
    await userEvent.click(within(vatRow).getByRole('button', { name: /delete/i }));

    const confirm = await screen.findByRole('dialog', { name: /delete VAT/i });
    expect(within(confirm).getByText(/2 product assignments/i)).toBeInTheDocument();
    expect(within(confirm).getByText(/1 category assignment/i)).toBeInTheDocument();

    // No sales references → confirm stays enabled
    expect(within(confirm).getByRole('button', { name: /delete/i })).not.toBeDisabled();
  });

  it('moves selection and focus with arrow keys in the tax type radiogroup', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const dialog = screen.getByRole('dialog');

    const exclusive = within(dialog).getByRole('radio', { name: /exclusive/i });
    const inclusive = within(dialog).getByRole('radio', { name: /inclusive/i });

    // Default (new tax): Exclusive selected → roving tabindex points at it.
    expect(exclusive).toHaveAttribute('aria-checked', 'true');
    expect(inclusive).toHaveAttribute('aria-checked', 'false');
    expect(exclusive).toHaveAttribute('tabindex', '0');
    expect(inclusive).toHaveAttribute('tabindex', '-1');

    // ArrowRight moves focus + selection to Inclusive.
    exclusive.focus();
    await userEvent.keyboard('{ArrowRight}');
    expect(inclusive).toHaveAttribute('aria-checked', 'true');
    expect(exclusive).toHaveAttribute('aria-checked', 'false');
    expect(inclusive).toHaveFocus();

    // ArrowLeft moves it back.
    await userEvent.keyboard('{ArrowLeft}');
    expect(exclusive).toHaveAttribute('aria-checked', 'true');
    expect(inclusive).toHaveAttribute('aria-checked', 'false');
    expect(exclusive).toHaveFocus();

    // The up/down twins are the RIGHT operand of both short-circuit tests in
    // the handler, so pressing only the horizontal arrows never evaluates them.
    // userEvent.keyboard dispatches arrow keys to the document rather than the
    // focused button here, so drive the handler on the node itself.
    // Up selects the PREVIOUS option (Exclusive), Down the next (Inclusive).
    fireEvent.keyDown(inclusive, { key: 'ArrowUp' });
    expect(exclusive).toHaveAttribute('aria-checked', 'true');
    expect(inclusive).toHaveAttribute('aria-checked', 'false');
    expect(exclusive).toHaveFocus();
    fireEvent.keyDown(exclusive, { key: 'ArrowDown' });
    expect(inclusive).toHaveAttribute('aria-checked', 'true');
    expect(inclusive).toHaveFocus();

    // A key in neither arm falls through BOTH guards: Tab leaves the group, so
    // the handler must neither preventDefault it nor move the selection. That
    // is the else arm of the whole chain, never taken by an arrow press.
    const tab = fireEvent.keyDown(inclusive, { key: 'Tab' });
    expect(tab).toBe(true);
    expect(inclusive).toHaveAttribute('aria-checked', 'true');
    expect(inclusive).toHaveFocus();
  });

  it('trims the name and keeps the rate an integer when saving', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const dialog = screen.getByRole('dialog');

    const nameInput = within(dialog).getByRole('textbox', { name: /tax name/i });
    fireEvent.change(nameInput, { target: { value: '  Sales Tax  ' } });
    const rateInput = within(dialog).getByRole('spinbutton', { name: /rate/i });
    fireEvent.change(rateInput, { target: { value: '825' } });

    await userEvent.click(within(dialog).getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('create_tax_rate_scoped', expect.objectContaining({
        args: expect.objectContaining({ name: 'Sales Tax', rateBps: 825 }),
      }));
    });
  });

  it('disables the category save button until the assignment changes', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    // Open the category edit modal for Food (Sales Tax already assigned).
    const foodRow = screen.getByText('Food').closest('tr')!;
    await userEvent.click(within(foodRow).getByRole('button', { name: /edit/i }));

    const dialog = screen.getByRole('dialog');
    const saveBtn = within(dialog).getByRole('button', { name: /save/i });

    // Unchanged assignment → save disabled (no no-op IPC round-trip).
    expect(saveBtn).toBeDisabled();

    // Toggle VAT on → save enabled.
    await userEvent.click(within(dialog).getByRole('checkbox', { name: /VAT/i }));
    expect(saveBtn).toBeEnabled();

    // Toggle VAT back off → save disabled again.
    await userEvent.click(within(dialog).getByRole('checkbox', { name: /VAT/i }));
    expect(saveBtn).toBeDisabled();
  });

  it('rejects a non-integer rate instead of silently truncating it', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const dialog = screen.getByRole('dialog');

    const nameInput = within(dialog).getByRole('textbox', { name: /tax name/i });
    fireEvent.change(nameInput, { target: { value: 'Decimal Tax' } });
    const rateInput = within(dialog).getByRole('spinbutton', { name: /rate/i });
    fireEvent.change(rateInput, { target: { value: '825.5' } });

    await userEvent.click(within(dialog).getByRole('button', { name: /save/i }));

    // No create command should fire; the modal stays open for correction.
    await waitFor(() => {
      expect(invokeMock).not.toHaveBeenCalledWith('create_tax_rate_scoped', expect.anything());
    });
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });
});

// ── E1-8: rounding provenance badge (over the E1-5 batch read) ──

describe('TaxConfigurationScreen rounding provenance (E1-8)', () => {
  beforeEach(() => {
    invokeMock.mockClear();
    resetUnmatchedInvokes();
    setRoundingModesMock({});
  });

  it('badge falls back to the store preference when the directive is null', async () => {
    setRoundingModesMock({ 'tax-1': null, 'tax-2': null });
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await screen.findAllByText(/store preference/i);
    // The preference value is surfaced, not just a generic label.
    expect(screen.getAllByText(/Rounding: half_up \(store preference\)/).length).toBe(2);
  });

  it('badge shows the statutory directive when one is stored', async () => {
    setRoundingModesMock({ 'tax-1': 'truncate', 'tax-2': null });
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await screen.findAllByText(/statutory/i);
    expect(screen.getByText('Rounding: truncate (statutory)')).toBeInTheDocument();
    expect(screen.getAllByText(/store preference/i).length).toBe(1);
  });

  it('a failed batch read degrades to the preference label, never a fabricated directive', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_tax_rate_rounding_modes_scoped') return Promise.reject(new Error('down'));
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await screen.findAllByText(/store preference/i);
    expect(screen.queryByText(/statutory/i)).not.toBeInTheDocument();
  });

  // The case above covers a read that never answered. This one covers the case
  // the screen's own comment at TaxConfigurationScreen.tsx:172-174 speaks of --
  // "a failure leaves the previous map" -- where an EARLIER read did answer, and
  // a later one failed. Both arms are needed: the harness mock hands back the
  // SAME array object every call, so `rates` never changes identity and the
  // rounding effect never re-runs. Returning a fresh copy models what a real IPC
  // reply does, and the write below is what re-triggers the read in production.
  it('a failed RE-read leaves the map it holds and records that the read failed', async () => {
    let roundingDown = false;
    const base = invokeMock.getMockImplementation();
    invokeMock.mockImplementation((cmd: string, ...rest: unknown[]) => {
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve([...SAMPLE_TAX_RATES]);
      if (cmd === 'list_tax_rate_rounding_modes_scoped' && roundingDown) {
        return Promise.reject(new Error('rounding read down'));
      }
      return base(cmd, ...rest);
    });
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    try {
      setRoundingModesMock({ 'tax-1': 'truncate', 'tax-2': null });
      renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
      await waitForTable();
      // The rounding map is its own read, landing after the table paints.
      await waitFor(() => {
        expect(screen.getByText('Rounding: truncate (statutory)')).toBeInTheDocument();
      });

      roundingDown = true;
      await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
      const addDialog = screen.getByRole('dialog');
      await userEvent.type(within(addDialog).getByLabelText('Tax Name'), 'Room Tax');
      await userEvent.type(within(addDialog).getByLabelText('Rate (%)'), '500');
      await userEvent.click(within(addDialog).getByRole('button', { name: /save/i }));
      await waitFor(() => expect(
        invokeMock.mock.calls.filter((c: unknown[]) => c[0] === 'list_tax_rate_rounding_modes_scoped').length,
      ).toBeGreaterThanOrEqual(2));

      // The read failed, so nothing may be written over the answered map:
      // tax-1 keeps its directive, and only the genuinely-null tax-2 renders
      // the preference. And the failure is recorded, not swallowed.
      await waitFor(() => {
        expect(errorSpy.mock.calls.some((c: unknown[]) => String(c[0]).includes('rounding'))).toBe(true);
      });
      expect(screen.getByText('Rounding: truncate (statutory)')).toBeInTheDocument();
      expect(screen.getAllByText(/store preference/i).length).toBe(1);

      // The write path is the stake: a wiped map seeds '' (the preference arm)
      // into the editor, so saving any other field after a failed rounding
      // read would silently flip the rate's rounding directive.
      const salesTaxRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
      await userEvent.click(within(salesTaxRow).getByRole('button', { name: /edit/i }));
      expect(within(screen.getByRole('dialog')).getByLabelText(/rounding mode/i)).toHaveValue('truncate');
    } finally {
      errorSpy.mockRestore();
    }
  });
});

describe('TaxConfigurationScreen rounding select (E1-6)', () => {
  beforeEach(() => {
    invokeMock.mockClear();
    resetUnmatchedInvokes();
    setRoundingModesMock({});
  });

  it("select defaults to '' and the payload omits roundingMode on the preference arm", async () => {
    setRoundingModesMock({ 'tax-1': null, 'tax-2': null });
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const dialog = screen.getByRole('dialog');
    // The '' option states WHICH preference applies — no bare 'default'.
    expect(within(dialog).getByLabelText(/rounding mode/i)).toHaveValue('');
    expect(within(dialog).getByText(/store preference/i)).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Tax Name'), 'Room Tax');
    await userEvent.type(within(dialog).getByLabelText('Rate (%)'), '500');
    await userEvent.click(within(dialog).getByRole('button', { name: /save/i }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('create_tax_rate_scoped', expect.objectContaining({
        args: expect.not.objectContaining({ roundingMode: expect.anything() }),
      }));
    });
  });

  it('sends the chosen statutory mode through the create payload', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const dialog = screen.getByRole('dialog');
    await userEvent.type(within(dialog).getByLabelText('Tax Name'), 'Room Tax');
    await userEvent.type(within(dialog).getByLabelText('Rate (%)'), '500');
    await userEvent.selectOptions(within(dialog).getByLabelText(/rounding mode/i), 'half_up');
    await userEvent.click(within(dialog).getByRole('button', { name: /save/i }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('create_tax_rate_scoped', expect.objectContaining({
        args: expect.objectContaining({ roundingMode: 'half_up' }),
      }));
    });
  });

  it('scoped rows render the select READ-ONLY (D8 hub-only authoring)', async () => {
    setRoundingModesMock({ 'tax-1': 'truncate', 'tax-2': null });
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    // The editor seeds its select from the batch map — wait until the
    // E1-8 badge fetch has actually resolved and rendered.
    await screen.findByText(/Rounding: truncate \(statutory\)/i);
    // tax-1 is location-scoped — its directive comes from the hub and
    // the device arm must not be able to edit it.
    const scopedRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    await userEvent.click(within(scopedRow).getByRole('button', { name: /edit/i }));
    let dialog = screen.getByRole('dialog');
    const scopedSelect = within(dialog).getByLabelText(/rounding mode/i) as HTMLSelectElement;
    expect(scopedSelect).toBeDisabled();
    expect(scopedSelect).toHaveValue('truncate');
    expect(within(dialog).getByText(/authored at the hub/i)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: /cancel/i }));
    // tax-2 is tenant-global: the device authoring arm, seeded with its
    // stored directive (none → the preference arm).
    const globalRow = screen.getAllByText('VAT')[0]!.closest('tr')!;
    await userEvent.click(within(globalRow).getByRole('button', { name: /edit/i }));
    dialog = screen.getByRole('dialog');
    const globalSelect = within(dialog).getByLabelText(/rounding mode/i) as HTMLSelectElement;
    expect(globalSelect).toBeEnabled();
    expect(globalSelect).toHaveValue('');
    expect(within(dialog).queryByText(/authored at the hub/i)).toBeNull();
  });
});


// ── F2-8: tax-config writes invalidate the cart-tax cache ──

describe('TaxConfigurationScreen cart-tax cache invalidation (F2-8)', () => {
  const CART_TOKEN = 'tok_f28';
  const CART_LINES = [{ sku: 'SKU-1', qty: 2, unit_price_minor: 1000 }];
  let computeDown: boolean;
  // Set per-test: the backend's last-covering-row guard refuses the
    // delete (a Validation rejection routed by command, not a
    // once-queued rejection that would hit the next load call).
  let deleteRefused: boolean;

  beforeEach(() => {
    invokeMock.mockClear();
    resetUnmatchedInvokes();
    computeDown = false;
    deleteRefused = false;
    // The hook consults the SAME module map the screen writes invalidate.
    invalidateCartTaxCache();
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'compute_cart_tax_scoped') {
        return computeDown
          ? Promise.reject(new Error('ipc down'))
          : Promise.resolve({ taxMinor: 1700, hasExclusive: false });
      }
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(SAMPLE_TAX_RATES);
      if (cmd === 'list_categories' || cmd === 'list_categories_scoped') return Promise.resolve(SAMPLE_CATEGORIES);
      if (cmd === 'list_category_tax_rates_scoped') return Promise.resolve(SAMPLE_CAT_TAX_RATES);
      if (cmd === 'list_tax_rate_rounding_modes_scoped') return Promise.resolve({});
      if (cmd === 'create_tax_rate_scoped') return Promise.resolve({ ...SAMPLE_TAX_RATES[0], name: 'New Tax' });
      if (cmd === 'update_tax_rate_scoped') return Promise.resolve(SAMPLE_TAX_RATES[0]);
      if (cmd === 'delete_tax_rate_scoped') {
        return deleteRefused
          ? Promise.reject({ kind: 'invalid', message: 'needs replacement' })
          : Promise.resolve(undefined);
      }
      if (cmd === 'get_tax_rate_dependency_counts_scoped') return Promise.resolve({ products: 0, categories: 0, sale_lines: 0 });
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });
  });

  /** Prime the cache, run the screen write, then force a failing
   *  recompute: without the invalidation the matching signature would
   *  classify the stale answer as fresh (`caution`); with it the same
   *  recompute must be `unknown` — and the fresh IPC call is visible.
   */
  async function pinFreshRecomputeAfterWrite(write: () => Promise<void>) {
    const first = renderHook(() => useCartTax(CART_TOKEN, CART_LINES, 'IDR'));
    await waitFor(() => expect(first.result.current.severity).toBe('ok'));
    first.unmount();
    const callsAfterPrime = invokeMock.mock.calls.filter((c: string[]) => c[0] === 'compute_cart_tax_scoped').length;

    await write();

    computeDown = true;
    const second = renderHook(() => useCartTax(CART_TOKEN, CART_LINES, 'IDR'));
    await waitFor(() => expect(second.result.current.severity).toBe('unknown'));
    // The recompute ISSUED its own IPC — nothing was served from cache.
    const callsAfter = invokeMock.mock.calls.filter((c: string[]) => c[0] === 'compute_cart_tax_scoped').length;
    expect(callsAfter).toBe(callsAfterPrime + 1);
    second.unmount();
  }

  it('a successful rate create drops the cached signature (fresh recompute, never caution)', async () => {
    await pinFreshRecomputeAfterWrite(async () => {
      renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
      await waitForTable();
      await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
      const dialog = screen.getByRole('dialog');
      await userEvent.type(within(dialog).getByLabelText('Tax Name'), 'Cache Bust');
      await userEvent.type(within(dialog).getByLabelText('Rate (%)'), '500');
      await userEvent.click(within(dialog).getByRole('button', { name: /save/i }));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    });
  });

  it('a successful rate delete drops the cached signature too', async () => {
    await pinFreshRecomputeAfterWrite(async () => {
      renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
      await waitForTable();
      const row = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
      await userEvent.click(within(row).getByRole('button', { name: /delete/i }));
      const confirm = await screen.findByRole('dialog', { name: /delete sales tax/i });
      await userEvent.click(within(confirm).getByRole('button', { name: /delete/i }));
      await waitFor(() => expect(screen.queryByRole('dialog', { name: /delete sales tax/i })).toBeNull());
    });
  });

  it('a REFUSED delete (backend guard) leaves the cache intact', async () => {
    const first = renderHook(() => useCartTax(CART_TOKEN, CART_LINES, 'IDR'));
    await waitFor(() => expect(first.result.current.severity).toBe('ok'));
    first.unmount();
    deleteRefused = true;
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    const row = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    await userEvent.click(within(row).getByRole('button', { name: /delete/i }));
    const confirm = await screen.findByRole('dialog', { name: /delete sales tax/i });
    await userEvent.click(within(confirm).getByRole('button', { name: /delete/i }));
    // Refusal dialog means the write never happened.
    await screen.findByText(/last rate covering its tier/i);
    computeDown = true;
    const second = renderHook(() => useCartTax(CART_TOKEN, CART_LINES, 'IDR'));
    await waitFor(() => expect(second.result.current.severity).toBe('caution'));
    // Cache SURVIVED the refusal — the old answer is still accurate.
    second.unmount();
  });
});

describe('TaxConfigurationScreen — failure arms (round 65)', () => {
  it('keeps the delete dialog usable when the dependency counts cannot be read', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const salesTaxRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    // The counts are best-effort: the dialog opens on the generic copy so a
    // failed look-up never blocks the operator from deleting.
    invokeMock.mockRejectedValueOnce(new Error('counts unavailable'));
    await userEvent.click(within(salesTaxRow).getByRole('button', { name: /delete/i }));

    const confirm = await screen.findByRole('dialog', { name: /delete sales tax/i });
    await userEvent.click(within(confirm).getByRole('button', { name: /delete/i }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('delete_tax_rate_scoped', expect.objectContaining({ id: 'tax-1' }));
    });
  });

  it('reports a failed delete and closes the dialog it can no longer honour', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const vatRow = screen.getByText('VAT').closest('tr')!;
    await userEvent.click(within(vatRow).getByRole('button', { name: /delete/i }));
    const confirm = await screen.findByRole('dialog', { name: /delete VAT/i });

    // A plain (non-Validation) failure takes the toast arm, not the replacement
    // arm: there is no remedy to offer for a disk error.
    invokeMock.mockRejectedValueOnce(new Error('disk I/O error'));
    await userEvent.click(within(confirm).getByRole('button', { name: /delete/i }));

    expect(await screen.findByText('Failed to delete tax rate')).toBeInTheDocument();
    // The row must survive a refused delete: the cache still holds it.
    expect(screen.getByText('VAT')).toBeInTheDocument();
  });

  it('reports a failed tier-move write instead of closing silently', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const salesTaxRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    await userEvent.click(within(salesTaxRow).getByRole('button', { name: /edit/i }));
    const modal = await screen.findByRole('dialog');
    await userEvent.clear(within(modal).getByLabelText('Location id'));
    const saveBtn = within(modal).getByTestId('settings-popup-save');
    await waitFor(() => expect((saveBtn as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(saveBtn);

    let consent: HTMLElement | null = null;
    await waitFor(() => {
      consent = document.querySelector('[data-testid="confirm-dialog-confirm"]') as HTMLElement | null;
      expect(consent, 'no tier-move consent dialog opened').not.toBeNull();
    });
    // The operator approved the move; the write then fails.
    invokeMock.mockRejectedValueOnce(new Error('write refused'));
    fireEvent.click(consent as unknown as HTMLElement);

    expect(await screen.findByText('Failed to save tax rate')).toBeInTheDocument();
  });

  it('keeps the category dialog open when the assignment write fails', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const foodRow = screen.getByText('Food').closest('tr')!;
    await userEvent.click(within(foodRow).getByRole('button', { name: /edit/i }));
    const dialog = await screen.findByRole('dialog');
    const checks = within(dialog).getAllByRole('checkbox');
    await userEvent.click(checks[1]!);

    invokeMock.mockRejectedValueOnce(new Error('assignment refused'));
    await userEvent.click(within(dialog).getByTestId('settings-popup-save'));

    expect(await screen.findByText('Failed to save category tax rates')).toBeInTheDocument();
    // A failed write must not close the popup: the operator's ticked boxes are
    // still the intent they expressed.
    expect(screen.getByTestId('settings-popup-save')).toBeInTheDocument();
  });
});

describe('TaxConfigurationScreen — modal controls and dialog cancels (round 65b)', () => {
  it('drives the create modal controls left dark by the read-only cases', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    await userEvent.click(screen.getByRole('button', { name: /add tax rate/i }));
    const modal = await screen.findByRole('dialog');

    // The tax-type radiogroup: the two buttons are tabbable one at a time and
    // toggled by a click; the INCLUSIVE arm is the one the create default is not.
    const inclusive = within(modal).getByRole('radio', { name: /inclusive/i });
    await userEvent.click(inclusive);
    expect(inclusive).toHaveAttribute('aria-checked', 'true');
    const exclusive = within(modal).getByRole('radio', { name: /exclusive/i });
    await userEvent.click(exclusive);
    expect(exclusive).toHaveAttribute('aria-checked', 'true');

    // Set-as-default: the checkbox writes straight into the form state.
    const setDefault = within(modal).getByRole('checkbox', { name: /set as default/i }) as HTMLInputElement;
    await userEvent.click(setDefault);
    expect(setDefault.checked).toBe(true);

    // The scope fields are a CAUSE, not decoration: typing a legal entity clears
    // any location id, because the two tiers are exclusive (TAX-02).
    const entity = document.getElementById('tax-field-legal-entity') as HTMLInputElement;
    const location = document.getElementById('tax-field-location') as HTMLInputElement;
    await userEvent.type(location, 'loc-9');
    expect(location.value).toBe('loc-9');
    await userEvent.type(entity, 'le-1');
    await waitFor(() => expect(location.value).toBe(''));
    expect(entity.value).toBe('le-1');
  });

  it('cancels the delete dialog and the refusal dialog without writing', async () => {
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const vatRow = screen.getByText('VAT').closest('tr')!;
    await userEvent.click(within(vatRow).getByRole('button', { name: /delete/i }));
    const confirm = await screen.findByRole('dialog', { name: /delete VAT/i });
    await userEvent.click(within(confirm).getByRole('button', { name: /cancel/i }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /delete VAT/i })).toBeNull());
    expect(invokeMock).not.toHaveBeenCalledWith('delete_tax_rate_scoped', expect.anything());

    // The refusal dialog's own cancel must also reset the guard, or the next
    // delete would reopen the previous refusal instead of asking again.
    const salesTaxRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    await userEvent.click(within(salesTaxRow).getByRole('button', { name: /delete/i }));
    const confirm2 = await screen.findByRole('dialog', { name: /delete sales tax/i });
    invokeMock.mockRejectedValueOnce({ kind: 'invalid', message: 'needs a replacement rate' });
    await userEvent.click(within(confirm2).getByRole('button', { name: /delete/i }));
    const refusal = await screen.findByRole('dialog', { name: /cannot delete sales tax/i });
    await userEvent.click(within(refusal).getByRole('button', { name: /cancel/i }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: /cannot delete sales tax/i })).toBeNull());
  });
});


// ── Round 211: the scope seeds, the empty-map reset and the stale counts ──

describe('TaxConfigurationScreen — scope seeds, map reset and stale counts (round 211)', () => {
  it('seeds the legal-entity arm and sends it back, and still opens a scoped row with a null id', async () => {
    // :265/:266 and :274/:275 are the four scope seeds. The suite only ever
    // opened the LOCATION row with its id present, so the legal-entity arm and
    // both null-id fallbacks had never run — and the save then sent no scope at
    // all, leaving the tenant-global spread arm at :344 dark.
    const rates = [
      {
        ...SAMPLE_TAX_RATES[0],
        id: 'tax-le',
        name: 'Entity Tax',
        scope: { scope: 'legal_entity', legalEntityId: 'le-7', locationId: null },
      },
      {
        ...SAMPLE_TAX_RATES[1],
        id: 'tax-null-loc',
        name: 'Null Loc Tax',
        scope: { scope: 'location', legalEntityId: null, locationId: null },
      },
      {
        ...SAMPLE_TAX_RATES[1],
        id: 'tax-null-le',
        name: 'Null Entity Tax',
        scope: { scope: 'legal_entity', legalEntityId: null, locationId: null },
      },
    ];
    const base = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string, ...rest: unknown[]) => {
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(rates);
      if (cmd === 'update_tax_rate_scoped') return Promise.resolve(rates[0]);
      return base(cmd, ...rest);
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const entityRow = screen.getByText('Entity Tax').closest('tr')!;
    await userEvent.click(within(entityRow).getByRole('button', { name: /edit/i }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByLabelText('Legal entity id')).toHaveValue('le-7');
    expect(within(dialog).getByLabelText('Location id')).toHaveValue('');

    await userEvent.click(within(dialog).getByRole('button', { name: /save/i }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_tax_rate_scoped', expect.objectContaining({
        args: expect.objectContaining({ id: 'tax-le', legalEntityId: 'le-7' }),
      }));
    });
    // The tier is exclusive: the location arm must not ride along.
    const update = invokeMock.mock.calls.find((c: unknown[]) => c[0] === 'update_tax_rate_scoped')!;
    const wireArgs = (update[1] as { args: Record<string, unknown> }).args;
    expect(wireArgs).not.toHaveProperty('locationId');

    // A scoped row whose tier id is null must still open — the seed falls back
    // to '' rather than printing "undefined" into the field.
    const nullRow = screen.getByText('Null Loc Tax').closest('tr')!;
    await userEvent.click(within(nullRow).getByRole('button', { name: /edit/i }));
    const nullDialog = await screen.findByRole('dialog');
    expect(within(nullDialog).getByLabelText('Location id')).toHaveValue('');
    expect(within(nullDialog).getByLabelText('Legal entity id')).toHaveValue('');
    await userEvent.click(within(nullDialog).getByRole('button', { name: /cancel/i }));

    // The mirror case: a legal-entity row whose tier id is null. Its badge
    // must read "Legal entity · " with no invented id, not "· undefined".
    const nullEntityRow = screen.getByText('Null Entity Tax').closest('tr')!;
    const badge = within(nullEntityRow).getByText(/^Legal entity/);
    expect(badge.textContent).toMatch(/^Legal entity · ?$/);
    await userEvent.click(within(nullEntityRow).getByRole('button', { name: /edit/i }));
    const nullEntityDialog = await screen.findByRole('dialog');
    expect(within(nullEntityDialog).getByLabelText('Legal entity id')).toHaveValue('');
    expect(within(nullEntityDialog).getByLabelText('Location id')).toHaveValue('');
  });

  it('resets the rounding map when the last rate is deleted', async () => {
    // :228 keeps the empty case a no-op while the map is already empty. The
    // reset only runs on the OTHER arm: a map that still answers for rows that
    // no longer exist. Deleting the last rate is the only route there.
    let db = [...SAMPLE_TAX_RATES];
    const base = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string, ...rest: unknown[]) => {
      if (cmd === 'list_tax_rates_scoped') return Promise.resolve(db);
      if (cmd === 'delete_tax_rate_scoped') {
        const args = rest[0] as { id: string };
        db = db.filter((r) => r.id !== args.id);
        return Promise.resolve(undefined);
      }
      return base(cmd, ...rest);
    });
    setRoundingModesMock({ 'tax-1': 'truncate', 'tax-2': null });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    await screen.findByText(/Rounding: truncate \(statutory\)/);

    for (const name of ['VAT', 'Sales Tax']) {
      const row = screen.getAllByText(name)[0]!.closest('tr')!;
      await userEvent.click(within(row).getByRole('button', { name: /delete/i }));
      const confirm = await screen.findByRole('dialog', { name: new RegExp('delete ' + name, 'i') });
      await userEvent.click(within(confirm).getByRole('button', { name: /delete/i }));
      await waitFor(() => expect(screen.queryByRole('dialog', { name: new RegExp('delete ' + name, 'i') })).toBeNull());
    }

    expect(await screen.findByText(/no tax rates configured/i)).toBeInTheDocument();
  });

  it('treats a null rounding payload as an empty map instead of crashing the badge', async () => {
    // :236 coerces the batch reply. The suite only ever answered with an
    // object, so an absent payload (a hub that omits the field) had never
    // reached the render — an undefined map would throw on Object.keys.
    const base = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string, ...rest: unknown[]) => {
      if (cmd === 'list_tax_rate_rounding_modes_scoped') return Promise.resolve(null);
      return base(cmd, ...rest);
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();
    // Both rows fall back to the preference label — nothing invents a directive.
    expect((await screen.findAllByText(/store preference/i)).length).toBe(2);
    expect(screen.queryByText(/statutory/i)).not.toBeInTheDocument();
  });

  it('drops dependency counts that answer for a rate the operator has moved past', async () => {
    // :409/:414/:421 are the three stale-response guards around the counts
    // read. Every existing case answered for the rate still pending, so no
    // guard had ever refused an answer.
    const pending: Array<{ resolve: (v: unknown) => void; reject: (e: unknown) => void }> = [];
    const base = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string, ...rest: unknown[]) => {
      if (cmd === 'get_tax_rate_dependency_counts_scoped') {
        return new Promise((resolve, reject) => { pending.push({ resolve, reject }); });
      }
      return base(cmd, ...rest);
    });

    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const rowFor = (name: string) => screen.getAllByText(name)[0]!.closest('tr')!;
    await userEvent.click(within(rowFor('Sales Tax')).getByRole('button', { name: /delete/i }));
    await userEvent.click(within(rowFor('VAT')).getByRole('button', { name: /delete/i }));
    expect(pending.length).toBe(2);

    // The first answer lands after the second request became the current one.
    await act(async () => { pending[0]!.resolve({ products: 0, categories: 0, sale_lines: 0 }); });
    expect(screen.queryByRole('dialog')).toBeNull();

    // Move the current selection back, then let the superseded request fail.
    await userEvent.click(within(rowFor('Sales Tax')).getByRole('button', { name: /delete/i }));
    await act(async () => { pending[1]!.reject(new Error('counts timed out')); });
    expect(screen.queryByRole('dialog')).toBeNull();

    // The answer for the rate that is still pending opens its dialog.
    await act(async () => { pending[2]!.resolve({ products: 0, categories: 0, sale_lines: 0 }); });
    expect(await screen.findByRole('dialog', { name: /delete sales tax/i })).toBeInTheDocument();
  });

  it('opens the category editor for a category that has no assignment row yet', async () => {
    // :474 and :520 fall back to [] when the batch map has no entry for the
    // category. Drinks is the unassigned category, and no existing case ever
    // opened its editor — the fallback and its "nothing changed yet" Save were
    // both unrun.
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const drinksRow = screen.getByText('Drinks').closest('tr')!;
    await userEvent.click(within(drinksRow).getByRole('button', { name: /edit/i }));
    const dialog = await screen.findByRole('dialog');
    const save = within(dialog).getByTestId('settings-popup-save');
    expect(save).toBeDisabled();

    // Assigning the first rate is a change against the empty original set.
    await userEvent.click(within(dialog).getByRole('checkbox', { name: /Sales Tax/ }));
    expect(save).toBeEnabled();
  });
});

describe('TaxConfigurationScreen — the cancels and the unmounting read (round 211b)', () => {
  it('cancels the tier-move consent without writing', async () => {
    // :1060 is the consent dialog's own cancel. The suite only ever CONFIRMED
    // the move, so the abort path (and the state it clears) was unrun.
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const salesTaxRow = screen.getAllByText('Sales Tax')[0]!.closest('tr')!;
    await userEvent.click(within(salesTaxRow).getByRole('button', { name: /edit/i }));
    const modal = await screen.findByRole('dialog');
    await userEvent.clear(within(modal).getByLabelText('Location id'));
    const saveBtn = within(modal).getByTestId('settings-popup-save');
    await waitFor(() => expect((saveBtn as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(saveBtn);

    const consent = await waitFor(() => {
      const el = document.querySelector('[data-testid="confirm-dialog-cancel"]') as HTMLElement | null;
      expect(el, 'no tier-move consent dialog opened').not.toBeNull();
      return el as HTMLElement;
    });
    fireEvent.click(consent);

    await waitFor(() => expect(document.querySelector('[data-testid="confirm-dialog-cancel"]')).toBeNull());
    expect(invokeMock).not.toHaveBeenCalledWith('update_tax_rate_scoped', expect.anything());
    expect(invokeMock).not.toHaveBeenCalledWith('create_tax_rate_scoped', expect.anything());
  });

  it('closes the category editor with its own close control', async () => {
    // :1073 is the popup's onClose. Opening the editor and SAVING was covered;
    // dismissing it (the arm a keyboard or a stray click takes) was not.
    renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
    await waitForTable();

    const drinksRow = screen.getByText('Drinks').closest('tr')!;
    await userEvent.click(within(drinksRow).getByRole('button', { name: /edit/i }));
    await screen.findByRole('dialog');
    await userEvent.click(screen.getByTestId('settings-popup-close'));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(invokeMock).not.toHaveBeenCalledWith('set_category_tax_rates_scoped', expect.anything());
  });

  it('ignores a rounding map that answers after the screen has gone', async () => {
    // The other arm of :236: the read is still in flight when the operator
    // leaves the screen, so the late answer must not write state.
    let settle: (v: unknown) => void = () => undefined;
    const base = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string, ...rest: unknown[]) => {
      if (cmd === 'list_tax_rate_rounding_modes_scoped') {
        return new Promise((resolve) => { settle = resolve; });
      }
      return base(cmd, ...rest);
    });

    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    try {
      const { unmount } = renderWithFluentSync(<ToastProvider><TaxConfigurationScreen /></ToastProvider>, taxFtl);
      await waitForTable();
      unmount();
      await act(async () => { settle({ 'tax-1': 'truncate', 'tax-2': null }); });
      expect(errorSpy).not.toHaveBeenCalled();
    } finally {
      errorSpy.mockRestore();
    }
  });
});
