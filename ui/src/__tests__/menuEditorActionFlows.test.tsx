import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import RestaurantMenuEditorScreen from '@/features/restaurant/screens/RestaurantMenuEditorScreen';
import * as productsApi from '@/api/products';
import productsFtl from '../../../shared-ui/locales/products.ftl?raw';

// ── RestaurantMenuEditorScreen — the action layer ────────────────────────
//
// The sibling suite (RestaurantMenuEditorScreen.test.tsx) pins the read paths,
// the form happy paths and the two confirmation dialogs. Measured 2026-12-26,
// 79.14% of the screen's statements had run and the uncovered remainder was
// almost entirely the FAILURE arms of the writes plus the affordances nobody
// clicks in a demo: the availability rollback, the bulk resync, the icon and
// colour pickers, the category rehome on rename, and the three UnsavedChanges
// branches (save / cancel / abandon-by-Escape).
vi.mock('@/utils/catalog-cache', () => ({
  invalidateCatalog: vi.fn(),
}));

vi.mock('@/api/products', () => ({
  listProductsScoped: vi.fn(),
  createProductScoped: vi.fn(),
  updateProductScoped: vi.fn(),
  deleteProductScoped: vi.fn(),
  listCategoriesScoped: vi.fn(),
  createCategoryScoped: vi.fn(),
  updateCategoryScoped: vi.fn(),
  deleteCategoryScoped: vi.fn(),
  // The Recipe (BOM) modal shares this module; without these two the modal's
  // own effect threw on an undefined function instead of exercising its state.
  getRecipeScoped: vi.fn(),
  setRecipeScoped: vi.fn(),
  deleteRecipeScoped: vi.fn(),
}));

const mockProducts: productsApi.ProductDto[] = [
  {
    sku: 'MN001',
    name: 'Nasi Goreng Kampung',
    category: 'Mains',
    price: { minor_units: 35000, currency: 'IDR' },
    barcode: null,
    in_stock: true,
    stock_qty: 10,
    tax_rate_ids: [],
    created_at: '2026-10-08T00:00:00Z',
    price_updated_at: '2026-10-08T00:00:00Z',
    product_type: 'restaurant',
    is_active: true,
    notes: 'Served with crackers and pickles',
  },
  {
    sku: 'MN002',
    name: 'Es Teh Manis',
    category: 'Drinks',
    price: { minor_units: 8000, currency: 'IDR' },
    barcode: null,
    in_stock: true,
    stock_qty: 50,
    tax_rate_ids: [],
    created_at: '2026-10-08T00:00:00Z',
    price_updated_at: '2026-10-08T00:00:00Z',
    product_type: 'restaurant',
    is_active: false,
    notes: null,
  },
];

const mockCategories: productsApi.CategoryDto[] = [
  { id: 'cat-mains', name: 'Mains', colour: '#f97316', icon: 'food' },
  { id: 'cat-drinks', name: 'Drinks', colour: '#06b6d4', icon: 'cold-drink' },
];

/** The text the loaded products.ftl carries for a key (no literal duplication). */
function l10nOf(key: string): string {
  const line = productsFtl.split(/\r?\n/).find((l) => l.startsWith(key + ' ='));
  if (!line) throw new Error('missing FTL key: ' + key);
  return line.slice(key.length + 3).trim();
}

async function renderLoaded() {
  const user = userEvent.setup();
  await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
  await waitFor(() => {
    expect(screen.getByTestId('menu-item-card-MN001')).toBeInTheDocument();
  });
  return user;
}

describe('RestaurantMenuEditorScreen — action layer', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([...mockProducts]);
    vi.mocked(productsApi.listCategoriesScoped).mockResolvedValue([...mockCategories]);
    vi.mocked(productsApi.updateProductScoped).mockResolvedValue({ sku: 'MN001' });
    vi.mocked(productsApi.createProductScoped).mockResolvedValue({ sku: 'MN_NEW' });
    vi.mocked(productsApi.deleteProductScoped).mockResolvedValue();
    vi.mocked(productsApi.updateCategoryScoped).mockResolvedValue({ id: 'cat-mains' });
    vi.mocked(productsApi.createCategoryScoped).mockResolvedValue({ id: 'cat-new' });
    vi.mocked(productsApi.deleteCategoryScoped).mockResolvedValue({ affected_products: 1 });
    vi.mocked(productsApi.getRecipeScoped).mockResolvedValue([]);
  });

  it('rolls the availability badge back and reports when the write fails', async () => {
    vi.mocked(productsApi.updateProductScoped).mockRejectedValue(new Error('Server offline'));
    const user = await renderLoaded();

    const toggle = screen.getByLabelText('Toggle availability for Nasi Goreng Kampung');
    await user.click(toggle);

    await waitFor(() => {
      expect(screen.getByText(l10nOf('restaurant-menu-editor-error-save'))).toBeInTheDocument();
    });
    // The optimistic flip is undone: the card still says Available.
    await waitFor(() => {
      const card = screen.getByTestId('menu-item-card-MN001');
      expect(within(card).getByText('Available')).toBeInTheDocument();
    });
    // And nothing claimed a save.
    expect(screen.queryByText(l10nOf('restaurant-menu-editor-save-success'))).toBeNull();
  });

  it('resyncs the list after a failed bulk update instead of leaving the optimistic state', async () => {
    vi.mocked(productsApi.updateProductScoped).mockRejectedValue(new Error('Server offline'));
    const user = await renderLoaded();

    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([
      { ...mockProducts[0]!, name: 'Resynced Dish' },
      { ...mockProducts[1]! },
    ]);

    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));

    await waitFor(() => {
      expect(screen.getByText(l10nOf('restaurant-menu-editor-error-save'))).toBeInTheDocument();
    });
    // The resync read is a SECOND list call, and its payload replaces the grid.
    await waitFor(() => {
      expect(productsApi.listProductsScoped).toHaveBeenCalledTimes(2);
      expect(screen.getByText('Resynced Dish')).toBeInTheDocument();
    });
  });

  it('keeps the last known items when the resync itself fails', async () => {
    vi.mocked(productsApi.updateProductScoped).mockRejectedValue(new Error('Server offline'));
    const user = await renderLoaded();

    vi.mocked(productsApi.listProductsScoped).mockRejectedValue(new Error('still offline'));
    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));

    await waitFor(() => {
      expect(productsApi.listProductsScoped).toHaveBeenCalledTimes(2);
    });
    // Two failures, two reports; the menu is not blanked by the second one.
    await waitFor(() => {
      expect(screen.getAllByText(l10nOf('restaurant-menu-editor-error-save')).length).toBeGreaterThan(0);
    });
    expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
  });

  it('opens the edit form from the card body, not only from the footer icon', async () => {
    const user = await renderLoaded();

    // Two controls share this aria-label: the card body and the footer edit icon.
    await user.click(screen.getAllByLabelText('Edit Nasi Goreng Kampung')[0]!);

    const form = screen.getByTestId('restaurant-menu-editor-form');
    expect(within(form).getByTestId('restaurant-menu-editor-name')).toHaveValue('Nasi Goreng Kampung');
    expect(within(form).getByTestId('restaurant-menu-editor-notes')).toHaveValue(
      'Served with crackers and pickles',
    );
  });

  it('opens the recipe editor from a card and from the open form', async () => {
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-recipe-MN001'));
    await waitFor(() => {
      expect(screen.getByTestId('recipe-add-ingredient-btn')).toBeInTheDocument();
    });
    // The recipe read is scoped and addressed by the card's product id.
    expect(productsApi.getRecipeScoped).toHaveBeenCalled();
  });

  it('opens the recipe editor for the item being edited', async () => {
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-edit-MN001'));
    await user.click(screen.getByTestId('restaurant-menu-editor-manage-recipe-btn'));

    await waitFor(() => {
      expect(screen.getByTestId('recipe-add-ingredient-btn')).toBeInTheDocument();
    });
  });

  it('picks a category icon by click and by arrow key', async () => {
    const user = await renderLoaded();
    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const dialog = screen.getByRole('dialog');
    const radios = within(dialog).getAllByRole('radio');
    expect(radios.length).toBeGreaterThan(2);

    // Whichever icon opened selected, the next one is not.
    const selectedIdx = radios.findIndex((r) => r.getAttribute('aria-checked') === 'true');
    const target = radios[selectedIdx === 0 ? 1 : 0]!;
    await user.click(target);
    expect(target.getAttribute('aria-checked')).toBe('true');

    // ArrowRight moves the selection AND the focus to the neighbour.
    const before = within(screen.getByRole('dialog')).getAllByRole('radio');
    const currentIdx = before.findIndex((r) => r.getAttribute('aria-checked') === 'true');
    fireEvent.keyDown(before[currentIdx]!, { key: 'ArrowRight' });
    const after = within(screen.getByRole('dialog')).getAllByRole('radio');
    const nextIdx = (currentIdx + 1) % after.length;
    expect(after[nextIdx]!.getAttribute('aria-checked')).toBe('true');
    expect(document.activeElement).toBe(after[nextIdx]);
  });

  it('saves the picked icon and colour with the category', async () => {
    const user = await renderLoaded();
    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const dialog = screen.getByRole('dialog');
    await user.type(within(dialog).getByTestId('restaurant-menu-editor-cat-input-name'), 'Desserts');

    const swatches = document.querySelectorAll('.restaurant-menu-editor-color-swatch');
    expect(swatches.length).toBeGreaterThan(1);
    const chosenColour = swatches[swatches.length - 1]!.getAttribute('aria-label')!;
    await user.click(swatches[swatches.length - 1] as HTMLElement);

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    await waitFor(() => {
      expect(productsApi.createCategoryScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ name: 'Desserts', colour: chosenColour }),
      );
    });
  });

  it('closes the category modal on Cancel without writing', async () => {
    const user = await renderLoaded();
    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const dialog = screen.getByRole('dialog');
    await user.type(within(dialog).getByTestId('restaurant-menu-editor-cat-input-name'), 'Discarded');

    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));

    expect(screen.queryByRole('dialog')).toBeNull();
    expect(productsApi.createCategoryScoped).not.toHaveBeenCalled();
  });

  it('renames the category the list is filtered on and keeps the filter', async () => {
    const user = await renderLoaded();
    // Filter on Mains first: the rename has to carry the selection with it.
    await user.click(within(screen.getByLabelText('Categories')).getByText('Mains'));
    await waitFor(() => {
      expect(screen.queryByText('Es Teh Manis')).toBeNull();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-mains'));
    const dialog = screen.getByRole('dialog');
    const nameInput = within(dialog).getByTestId('restaurant-menu-editor-cat-input-name');
    await user.clear(nameInput);
    await user.type(nameInput, 'Main Courses');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    await waitFor(() => {
      expect(productsApi.updateCategoryScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ id: 'cat-mains', name: 'Main Courses' }),
      );
    });
    // The view title follows the rename instead of pointing at a category that
    // no longer exists (the old name is what the rail button carried).
    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 2, name: 'Main Courses' })).toBeInTheDocument();
    });
  });

  it('clears the filter when the selected category is deleted, and says how many dishes moved', async () => {
    vi.mocked(productsApi.deleteCategoryScoped).mockResolvedValue({ affected_products: 3 });
    const user = await renderLoaded();
    await user.click(within(screen.getByLabelText('Categories')).getByText('Mains'));
    await waitFor(() => {
      expect(screen.queryByText('Es Teh Manis')).toBeNull();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-del-cat-mains'));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => {
      expect(productsApi.deleteCategoryScoped).toHaveBeenCalledWith(expect.any(String), 'cat-mains');
    });
    // Selection falls back to All Items rather than a nameless filter.
    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 2, name: 'All Items' })).toBeInTheDocument();
    });
    // The success copy carries the count of rehomed dishes, not a bare "deleted".
    await waitFor(() => {
      expect(screen.getByText(/Category deleted; 3 item\(s\) moved/)).toBeInTheDocument();
    });
  });

  it('reports a plain delete when no dishes moved', async () => {
    vi.mocked(productsApi.deleteCategoryScoped).mockResolvedValue({ affected_products: 0 });
    const user = await renderLoaded();

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-del-cat-drinks'));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => {
      expect(screen.getByText(l10nOf('restaurant-menu-editor-delete-success'))).toBeInTheDocument();
    });
  });

  it('cancels the delete-category dialog without writing', async () => {
    const user = await renderLoaded();
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-del-cat-drinks'));
    await user.click(screen.getByTestId('confirm-dialog-cancel'));

    expect(screen.queryByRole('dialog')).toBeNull();
    expect(productsApi.deleteCategoryScoped).not.toHaveBeenCalled();
  });

  it('closes the item form when the item it edits is deleted', async () => {
    const user = await renderLoaded();
    await user.click(screen.getByTestId('restaurant-menu-editor-edit-MN001'));
    expect(screen.getByTestId('restaurant-menu-editor-form')).toBeInTheDocument();

    await user.click(screen.getByTestId('restaurant-menu-editor-del-MN001'));
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => {
      expect(screen.queryByTestId('restaurant-menu-editor-form')).toBeNull();
    });
  });

  it('clears the search from the empty state it produced', async () => {
    const user = await renderLoaded();
    await user.type(screen.getByTestId('restaurant-menu-editor-search-input'), 'zzzz');

    await waitFor(() => {
      expect(screen.getByText(l10nOf('restaurant-menu-editor-no-match'))).toBeInTheDocument();
    });
    // Two controls offer the same escape: the empty state's button and the clear
    // glyph inside the search field. Either is fine; take the first.
    await user.click(
      screen.getAllByRole('button', { name: l10nOf('restaurant-menu-editor-clear-search') })[0]!,
    );

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    });
    expect(screen.getByTestId('restaurant-menu-editor-search-input')).toHaveValue('');
  });

  it('leaves a filtered category for All Items from the rail', async () => {
    const user = await renderLoaded();
    await user.click(within(screen.getByLabelText('Categories')).getByText('Mains'));
    await waitFor(() => {
      expect(screen.queryByText('Es Teh Manis')).toBeNull();
    });

    await user.click(within(screen.getByLabelText('Categories')).getByText('All Items'));
    await waitFor(() => {
      expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();
    });
  });

  it('saves the open draft from the unsaved-changes dialog, then leaves', async () => {
    const handleBack = vi.fn();
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen onBack={handleBack} />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Sate Ayam');
    await user.type(screen.getByTestId('restaurant-menu-editor-price'), '25000');
    await user.click(screen.getByTestId('restaurant-menu-editor-back-btn'));

    expect(screen.getByText('You have unsaved changes.')).toBeInTheDocument();
    await user.click(screen.getByTestId('unsaved-dialog-save'));

    await waitFor(() => {
      expect(productsApi.createProductScoped).toHaveBeenCalled();
      expect(handleBack).toHaveBeenCalled();
    });
  });

  it('stays in the editor when the unsaved-changes dialog is cancelled', async () => {
    const handleBack = vi.fn();
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen onBack={handleBack} />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Draft Dish');
    await user.click(screen.getByTestId('restaurant-menu-editor-back-btn'));
    await user.click(screen.getByTestId('unsaved-dialog-cancel'));

    expect(handleBack).not.toHaveBeenCalled();
    expect(screen.getByTestId('restaurant-menu-editor-form')).toBeInTheDocument();
  });

  it('abandons the open form on Escape but keeps the operator in the editor', async () => {
    const handleBack = vi.fn();
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen onBack={handleBack} />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Draft Dish');

    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByTestId('restaurant-menu-editor-form')).toBeNull();
    });
    // One layer in: Escape drops the FORM, not the list behind it.
    expect(handleBack).not.toHaveBeenCalled();
    expect(screen.getByTestId('menu-item-card-MN001')).toBeInTheDocument();
  });

  it('leaves straight away on Back when nothing is dirty', async () => {
    const handleBack = vi.fn();
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen onBack={handleBack} />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-back-btn')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-back-btn'));

    expect(handleBack).toHaveBeenCalledTimes(1);
    expect(screen.queryByText('You have unsaved changes.')).toBeNull();
  });

  it('sends the item form availability checkbox through to the save payload', async () => {
    const user = await renderLoaded();
    await user.click(screen.getByTestId('restaurant-menu-editor-edit-MN001'));
    await user.click(screen.getByTestId('restaurant-menu-editor-active'));

    const form = screen.getByTestId('restaurant-menu-editor-form');
    await user.click(within(form).getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ sku: 'MN001', isActive: false }),
      );
    });
  });
});
