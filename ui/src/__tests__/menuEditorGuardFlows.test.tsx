//! RestaurantMenuEditorScreen — the arms the read paths and action layer still missed.
//!
//! Measured 2026-12-26 over the three suites that owned this screen
//! (RestaurantMenuEditorScreen.test.tsx, menuEditorActionFlows.test.tsx,
//! menuEditorStaleReload.test.tsx): 371/417 statements, 129/137 functions. What
//! was left was the no-session half of every write handler (the global test
//! harness always hands the screen a token), the categories read failure, the
//! bulk guard that fires on an already-uniform list, the unsaved-changes Escape
//! cascade, and a handful of pickers nobody clicks in a demo.
//!
//! The session token here is REACTIVE: `useWorkspace` reads a token store through
//! `useSyncExternalStore`, so clearing it re-renders the screen the way the real
//! provider does. That is what makes the `!sessionToken` guards real arms rather
//! than untestable theory.
//! Twelve statements remain and none of them is reachable from the DOM (measured
//! 405/417 after this file):
//!   • :323 the focus trap's own Escape callback — the screen's CAPTURE handler runs
//!     first, closes the category modal and stops propagation, so the trap never sees
//!     the key.
//!   • :532 the bulk handler's `bulkUpdating` re-entry guard — both bulk buttons are
//!     disabled while a bulk write is in flight, and React does not dispatch clicks
//!     from a disabled button.
//!   • :596, :620, :632, :647, :651, :669, :673, :687, :691 the `if (!prev) return
//!     prev` arms of the draft updaters — `draft` is set by the UI before any of those
//!     handlers can run, so the null arm is type-reachable only.
//!   • :830 the category save's `!categoryModal` guard — Enter and the Save button
//!     both live inside the modal that sets it.
//!
import { describe, it, expect, vi, beforeEach } from 'vitest';
import * as React from 'react';
import userEvent from '@testing-library/user-event';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import productsFtl from '@/locales/products.ftl?raw';
import salesFtl from '@/locales/sales.ftl?raw';

const tokenStore = vi.hoisted(() => {
  let token: string | null = 'tok-1';
  const listeners = new Set<() => void>();
  return {
    get: () => token,
    set: (next: string | null) => {
      token = next;
      listeners.forEach((l) => l());
    },
    subscribe: (l: () => void) => {
      listeners.add(l);
      return () => {
        listeners.delete(l);
      };
    },
  };
});

vi.mock('@/api/products', () => ({
  listProductsScoped: vi.fn(),
  createProductScoped: vi.fn(),
  updateProductScoped: vi.fn(),
  deleteProductScoped: vi.fn(),
  listCategoriesScoped: vi.fn(),
  createCategoryScoped: vi.fn(),
  updateCategoryScoped: vi.fn(),
  deleteCategoryScoped: vi.fn(),
}));

vi.mock('@/utils/catalog-cache', () => ({ invalidateCatalog: vi.fn() }));

// The real modal owns its own network and focus behaviour; only the screen's
// inline `onClose` wiring is under test here.
vi.mock('@/features/products/RecipeEditorModal', () => ({
  RecipeEditorModal: ({ onClose }: { onClose: () => void }) => (
    <button type="button" data-testid="recipe-mock-close" onClick={onClose}>
      close recipe
    </button>
  ),
}));

import RestaurantMenuEditorScreen from '@/features/restaurant/screens/RestaurantMenuEditorScreen';
import * as productsApi from '@/api/products';
import { useWorkspace } from '@/contexts/WorkspaceContext';

const AUTH_REQUIRED = 'Please sign in again to continue';

function l10nOf(key: string): string {
  const line = productsFtl.split(/\r?\n/).find((l) => l.startsWith(key + ' ='));
  if (!line) throw new Error('missing FTL key: ' + key);
  return line.slice(key.length + 3).trim();
}

const product = (
  sku: string,
  name: string,
  category: string,
  isActive = true,
): productsApi.ProductDto => ({
  sku,
  name,
  category,
  price: { minor_units: 35000, currency: 'IDR' },
  barcode: null,
  in_stock: true,
  stock_qty: 10,
  tax_rate_ids: [],
  created_at: '2026-10-08T00:00:00Z',
  price_updated_at: '2026-10-08T00:00:00Z',
  product_type: 'restaurant',
  is_active: isActive,
  notes: null,
});

const categories: productsApi.CategoryDto[] = [
  { id: 'cat-mains', name: 'Mains', colour: '#f97316', icon: 'food' },
  { id: 'cat-drinks', name: 'Drinks', colour: '#06b6d4', icon: 'cold-drink' },
];

async function renderLoaded(onBack?: () => void) {
  const user = userEvent.setup();
  await renderWithProviders(
    <RestaurantMenuEditorScreen {...(onBack ? { onBack } : {})} />,
    productsFtl,
    salesFtl,
  );
  await waitFor(() => expect(screen.getByTestId('menu-item-card-MN001')).toBeInTheDocument());
  return user;
}

describe('RestaurantMenuEditorScreen — session loss, read failures and pickers', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tokenStore.set('tok-1');
    vi.mocked(useWorkspace).mockImplementation(
      () =>
        ({
          sessionToken: React.useSyncExternalStore(tokenStore.subscribe, tokenStore.get),
        }) as unknown as ReturnType<typeof useWorkspace>,
    );
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([
      product('MN001', 'Nasi Goreng Kampung', 'Mains'),
      product('MN002', 'Es Teh Manis', 'Drinks', false),
      product('MN003', 'Plain Rice', ''),
    ]);
    vi.mocked(productsApi.listCategoriesScoped).mockResolvedValue([...categories]);
    vi.mocked(productsApi.updateProductScoped).mockResolvedValue({ sku: 'MN001' });
    vi.mocked(productsApi.createProductScoped).mockResolvedValue({ sku: 'MN_NEW' });
    vi.mocked(productsApi.deleteProductScoped).mockResolvedValue();
    vi.mocked(productsApi.createCategoryScoped).mockResolvedValue({ id: 'cat-new' });
    vi.mocked(productsApi.updateCategoryScoped).mockResolvedValue({ id: 'cat-mains' });
    vi.mocked(productsApi.deleteCategoryScoped).mockResolvedValue({ affected_products: 0 });
  });

  it('finishes loading without a session, then loads the menu when the session arrives', async () => {
    // `reloadData` returns early on a missing token and must still clear `loading`
    // -- otherwise the editor spins forever against a backend it cannot reach.
    tokenStore.set(null);
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl, salesFtl);

    await waitFor(() => expect(screen.queryByTestId('menu-item-card-MN001')).toBeNull());
    expect(productsApi.listProductsScoped).not.toHaveBeenCalled();

    tokenStore.set('tok-1');

    await waitFor(() => expect(screen.getByTestId('menu-item-card-MN001')).toBeInTheDocument());
  });

  it('reports a categories read failure instead of claiming the menu is empty', async () => {
    // The banner only replaces the EMPTY grid, so the products read has to fail too;
    // the categories failure alone still has dishes to paint.
    vi.mocked(productsApi.listProductsScoped).mockRejectedValue(new Error('products offline'));
    vi.mocked(productsApi.listCategoriesScoped).mockRejectedValue(new Error('categories offline'));
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl, salesFtl);

    expect(await screen.findByText(l10nOf('restaurant-menu-editor-load-failed'))).toBeInTheDocument();
    // Two failed reads, two reports.
    await waitFor(() =>
      expect(screen.getAllByText(l10nOf('restaurant-menu-editor-error-load')).length).toBeGreaterThanOrEqual(2),
    );
  });

  it('reports a refused availability toggle when the session has gone', async () => {
    const user = await renderLoaded();
    tokenStore.set(null);
    await waitFor(() => expect(screen.getByTestId('menu-item-card-MN001')).toBeInTheDocument());

    await user.click(screen.getByLabelText('Toggle availability for Nasi Goreng Kampung'));

    expect(await screen.findByText(AUTH_REQUIRED)).toBeInTheDocument();
    expect(productsApi.updateProductScoped).not.toHaveBeenCalled();
  });

  it('reports a refused bulk update when the session has gone', async () => {
    const user = await renderLoaded();
    tokenStore.set(null);
    await waitFor(() => expect(screen.getByTestId('restaurant-menu-editor-bulk-avail')).toBeInTheDocument());

    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));

    expect(await screen.findByText(AUTH_REQUIRED)).toBeInTheDocument();
    expect(productsApi.updateProductScoped).not.toHaveBeenCalled();
  });

  it('reports a refused item delete and category delete when the session has gone', async () => {
    const user = await renderLoaded();
    tokenStore.set(null);
    await waitFor(() => expect(screen.getByTestId('menu-item-card-MN001')).toBeInTheDocument());

    await user.click(screen.getByTestId('restaurant-menu-editor-del-MN001'));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    expect(await screen.findByText(AUTH_REQUIRED)).toBeInTheDocument();
    expect(productsApi.deleteProductScoped).not.toHaveBeenCalled();

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-del-cat-mains'));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => expect(screen.getAllByText(AUTH_REQUIRED).length).toBeGreaterThanOrEqual(1));
    expect(productsApi.deleteCategoryScoped).not.toHaveBeenCalled();
  });

  it('reports a refused category save when the session has gone', async () => {
    const user = await renderLoaded();
    tokenStore.set(null);
    await waitFor(() => expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument());

    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByTestId('restaurant-menu-editor-cat-input-name'), 'Desserts');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    expect(await screen.findByText(AUTH_REQUIRED)).toBeInTheDocument();
    expect(productsApi.createCategoryScoped).not.toHaveBeenCalled();
  });

  it('reports a refused item save instead of leaving the form silent', async () => {
    vi.mocked(productsApi.createProductScoped).mockRejectedValue(new Error('SKU already exists'));
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Sate Ayam');
    await user.click(screen.getByTestId('restaurant-menu-editor-save-btn'));

    expect(await screen.findByText(l10nOf('restaurant-menu-editor-error-save'))).toBeInTheDocument();
    expect(screen.getByTestId('restaurant-menu-editor-form')).toBeInTheDocument();
  });

  it('refuses a blank-name save driven through the form itself', async () => {
    // The header button is disabled on a blank name, so the handler's own guard is
    // only reachable through the form's submit event.
    await renderLoaded();
    const user = userEvent.setup();
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));

    fireEvent.submit(screen.getByTestId('restaurant-menu-editor-form'));

    await waitFor(() => expect(screen.getByTestId('restaurant-menu-editor-form')).toBeInTheDocument());
    expect(productsApi.createProductScoped).not.toHaveBeenCalled();
  });

  it('saves an item into no category as null, not as the empty string', async () => {
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-edit-MN003'));
    fireEvent.change(screen.getByTestId('restaurant-menu-editor-name'), { target: { value: 'Plain Rice' } });
    await user.click(screen.getByTestId('restaurant-menu-editor-save-btn'));

    await waitFor(() => expect(productsApi.updateProductScoped).toHaveBeenCalled());
    expect(vi.mocked(productsApi.updateProductScoped).mock.calls[0]![1]).toMatchObject({
      categoryId: null,
    });
  });

  it('reports a refused item delete', async () => {
    vi.mocked(productsApi.deleteProductScoped).mockRejectedValue(new Error('item is in use'));
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-del-MN001'));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    expect(await screen.findByText(l10nOf('restaurant-menu-editor-error-delete'))).toBeInTheDocument();
  });

  it('reports a refused category save and a refused category delete', async () => {
    vi.mocked(productsApi.createCategoryScoped).mockRejectedValue(new Error('name taken'));
    vi.mocked(productsApi.deleteCategoryScoped).mockRejectedValue(new Error('category in use'));
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByTestId('restaurant-menu-editor-cat-input-name'), 'Desserts');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    expect(await screen.findByText(l10nOf('restaurant-menu-editor-error-save'))).toBeInTheDocument();
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Cancel' }));

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-del-cat-drinks'));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    expect(await screen.findByText(l10nOf('restaurant-menu-editor-error-delete'))).toBeInTheDocument();
  });

  it('creates a category from the Enter key and refuses a blank one the same way', async () => {
    const user = await renderLoaded();
    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const input = await screen.findByTestId('restaurant-menu-editor-cat-input-name');

    fireEvent.keyDown(input, { key: 'Enter' });
    expect(productsApi.createCategoryScoped).not.toHaveBeenCalled();

    await user.type(input, 'Desserts');
    fireEvent.keyDown(input, { key: 'Enter' });

    await waitFor(() => expect(productsApi.createCategoryScoped).toHaveBeenCalledTimes(1));
  });

  it('hides every visible dish and does nothing when the list is already uniform', async () => {
    const user = await renderLoaded();

    // The two bulk buttons are opposites: hide targets the Active ones, and a second
    // press has nothing left to change.
    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-hide'));
    await waitFor(() => expect(productsApi.updateProductScoped).toHaveBeenCalled());

    vi.mocked(productsApi.updateProductScoped).mockClear();
    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));
    await waitFor(() => expect(productsApi.updateProductScoped).toHaveBeenCalled());

    vi.mocked(productsApi.updateProductScoped).mockClear();
    // Everything is available now, so this press has an empty target set.
    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));
    await new Promise((r) => setTimeout(r, 20));
    expect(productsApi.updateProductScoped).not.toHaveBeenCalled();
  });

  it('owns Escape: a draft is dropped, a dialog keeps the key, and a clean editor goes back', async () => {
    const onBack = vi.fn();
    const user = await renderLoaded(onBack);

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    expect(screen.getByTestId('restaurant-menu-editor-form')).toBeInTheDocument();
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByTestId('restaurant-menu-editor-form')).toBeNull());
    expect(onBack).not.toHaveBeenCalled();

    // A key pressed inside an open dialog belongs to the dialog, not to the back guard.
    await user.click(screen.getByTestId('restaurant-menu-editor-del-MN001'));
    fireEvent.keyDown(screen.getByTestId('confirm-dialog-confirm'), { key: 'Escape' });
    expect(onBack).not.toHaveBeenCalled();
    fireEvent.keyDown(document, { key: 'Escape' });

    // Clean editor, no dialog, no draft: the editor asks to leave.
    await waitFor(() => expect(onBack).toHaveBeenCalled());
  });

  it('drives the draft category picker, the modifier presets and the clear-search button', async () => {
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    fireEvent.change(screen.getByTestId('restaurant-menu-editor-draft-category'), {
      target: { value: 'Mains' },
    });
    expect((screen.getByTestId('restaurant-menu-editor-draft-category') as HTMLSelectElement).value).toBe('Mains');

    await user.click(screen.getByTestId('restaurant-menu-editor-add-group-btn'));
    // Three options first: clampModifierBounds keeps max <= optionCount, so a max
    // typed against an empty group is clamped straight back to 1.
    await user.click(screen.getByTestId('modifier-option-add-0'));
    await user.click(screen.getByTestId('modifier-option-add-0'));
    await user.click(screen.getByTestId('modifier-option-add-0'));
    await user.click(screen.getByTestId('modifier-preset-opt-single-0'));
    await user.click(screen.getByTestId('modifier-preset-req-single-0'));
    const bounds = document.querySelectorAll<HTMLInputElement>('.restaurant-menu-editor-bound-input');
    fireEvent.change(bounds[1]!, { target: { value: '3' } });
    const after = document.querySelectorAll<HTMLInputElement>('.restaurant-menu-editor-bound-input');
    expect(after[1]!.value).toBe('3');

    // The empty-search state only exists with the grid showing: drop the draft first
    // through the form's own Cancel (the Escape cascade needs an `onBack` prop).
    await user.click(within(screen.getByTestId('restaurant-menu-editor-form')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByTestId('restaurant-menu-editor-form')).toBeNull());
    await user.type(screen.getByTestId('restaurant-menu-editor-search-input'), 'zzz');
    await waitFor(() => expect(screen.getByText(l10nOf('restaurant-menu-editor-clear-search'))).toBeInTheDocument());
    await user.click(screen.getByText(l10nOf('restaurant-menu-editor-clear-search')));

    expect(screen.getByTestId('restaurant-menu-editor-search-input')).toHaveValue('');
  });

  it('closes the recipe editor from the modal it opened', async () => {
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-recipe-MN001'));
    await user.click(await screen.findByTestId('recipe-mock-close'));

    await waitFor(() => expect(screen.queryByTestId('recipe-mock-close')).toBeNull());
  });
});
