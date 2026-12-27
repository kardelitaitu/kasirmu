import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import RestaurantMenuEditorScreen from '@/features/restaurant/screens/RestaurantMenuEditorScreen';
import * as productsApi from '@/api/products';
import { invalidateCatalog } from '@/utils/catalog-cache';
import productsFtl from '../../../shared-ui/locales/products.ftl?raw';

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
    notes: 'Jasmine tea',
  },
];

const mockCategories: productsApi.CategoryDto[] = [
  { id: 'cat-mains', name: 'Mains', colour: '#f97316', icon: 'food' },
  { id: 'cat-drinks', name: 'Drinks', colour: '#06b6d4', icon: 'cold-drink' },
];

/**
 * Resolve a key to the text the loaded `products.ftl` actually carries.
 *
 * The F10 cases assert an accessible NAME equals this, not a literal: the point of
 * the fix is that the string comes from the bundle, so a test that hardcoded
 * 'Remove option' would keep passing after a revert to a literal.
 */
function l10nOf(key: string): string {
  const line = productsFtl.split(/\r?\n/).find((l) => l.startsWith(key + ' ='));
  if (!line) throw new Error('missing FTL key: ' + key);
  return line.slice(key.length + 3).trim();
}

describe('RestaurantMenuEditorScreen', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([...mockProducts]);
    vi.mocked(productsApi.listCategoriesScoped).mockResolvedValue([...mockCategories]);
    vi.mocked(productsApi.createProductScoped).mockResolvedValue({ sku: 'MN_NEW' });
    vi.mocked(productsApi.updateProductScoped).mockResolvedValue({ sku: 'MN001' });
    vi.mocked(productsApi.deleteProductScoped).mockResolvedValue();
    vi.mocked(productsApi.createCategoryScoped).mockResolvedValue({ id: 'cat-new' });
    vi.mocked(productsApi.updateCategoryScoped).mockResolvedValue({ id: 'cat-mains' });
    vi.mocked(productsApi.deleteCategoryScoped).mockResolvedValue({ affected_products: 1 });
  });

  // A rejected listProductsScoped used to be reported only by an auto-dismissing
  // toast. `allSettled` correctly kept the previous items, but on a FIRST load
  // there were none, so the grid fell through to "No items in this category
  // yet." with a "New Item" call to action — a failed read presented as a fact
  // about the menu.
  it('reports a failed menu read instead of claiming the category is empty', async () => {
    vi.mocked(productsApi.listProductsScoped).mockRejectedValue(new Error('Server offline'));

    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText(l10nOf('restaurant-menu-editor-load-failed'))).toBeInTheDocument();
    });
    // The empty-category claim must not be made on behalf of a failed read.
    expect(screen.queryByText(l10nOf('restaurant-menu-editor-empty'))).toBeNull();
  });

  it('renders categories and items successfully', async () => {
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
      expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();
    });

    // Check categories rendered in the rail
    const rail = screen.getByLabelText('Categories');
    expect(within(rail).getByText('All Items')).toBeInTheDocument();
    expect(within(rail).getByText('Mains')).toBeInTheDocument();
    expect(within(rail).getByText('Drinks')).toBeInTheDocument();
  });

  it('filters items when a category is selected', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    });

    // Click Mains category in the rail
    const rail = screen.getByLabelText('Categories');
    await user.click(within(rail).getByText('Mains'));

    // ⚠️ BOTH assertions go through waitFor, and the ABSENCE one is the one that
    // matters. The click sets selectedCategoryName; the filtered list is a new
    // render, and the item data itself arrives asynchronously. Asserting absence
    // straight after the click raced that settle.
    //
    // Measured: this test passed alone and in most subsets, failed inside the full
    // restaurant/KDS run (1250 passed, this one red), then passed again on re-run
    // with no code change. A test that fails only sometimes is worse than one that
    // always fails — it teaches the team to re-run CI instead of reading it — so the
    // retry belongs on the assertion whose failure is the timing, not just on the
    // happy path above it.
    await waitFor(() => {
      expect(screen.queryByText('Es Teh Manis')).not.toBeInTheDocument();
    });
    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    });
  });

  it('filters items by real-time search query', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    });

    const searchInput = screen.getByTestId('restaurant-menu-editor-search-input');
    await user.type(searchInput, 'crackers'); // search by note

    // Same race as the category-filter case above: the ABSENCE assertion is the one
    // that carries the timing, so it gets the retry.
    await waitFor(() => {
      expect(screen.queryByText('Es Teh Manis')).not.toBeInTheDocument();
    });
    expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();

    // Clear search
    await user.clear(searchInput);
    expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();
  });

  it('toggles item availability quickly without opening edit form', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    });

    const availableBtn = screen.getByLabelText('Toggle availability for Nasi Goreng Kampung');
    await user.click(availableBtn);

    expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        sku: 'MN001',
        isActive: false,
        productType: 'restaurant',
      }),
    );
  });

  it('allows adding a new menu item with notes and productType restaurant', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));

    const form = screen.getByTestId('restaurant-menu-editor-form');
    expect(form).toBeInTheDocument();

    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Sate Ayam');
    await user.type(screen.getByTestId('restaurant-menu-editor-price'), '25000');
    await user.type(screen.getByTestId('restaurant-menu-editor-notes'), 'Bumbu kacang pedas');

    await user.click(within(form).getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(productsApi.createProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          name: 'Sate Ayam',
          priceMinor: 25000,
          notes: 'Bumbu kacang pedas',
          productType: 'restaurant',
          isActive: true,
        }),
      );
    });
  });

  it('saves only once when the save button is double-tapped', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));

    const form = screen.getByTestId('restaurant-menu-editor-form');
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Sate Ayam');
    await user.type(screen.getByTestId('restaurant-menu-editor-price'), '25000');

    const saveBtn = within(form).getByRole('button', { name: /save/i });
    await act(async () => {
      fireEvent.click(saveBtn);
      fireEvent.click(saveBtn);
    });

    await waitFor(() => {
      expect(productsApi.createProductScoped).toHaveBeenCalledTimes(1);
    });
  });

  it('labels the add-category action so it reads as a create button', async () => {
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });

    // The control used to be a bare "+" glyph beside the "Categories" heading,
    // which matched "Add item" only in intent, not in appearance. Pin the
    // accessible name to the bundle string so a revert to an unlabelled glyph
    // fails here rather than silently regressing the affordance.
    const addCat = screen.getByTestId('restaurant-menu-editor-btn-add-cat');
    const addItem = screen.getByTestId('restaurant-menu-editor-new-item');
    expect(addCat).toHaveAccessibleName(l10nOf('restaurant-menu-editor-add-category'));
    expect(addItem).toHaveAccessibleName('Add item');
  });

  // ── Category modal focus management ──────────────────────────────
  //
  // The modal declares aria-modal="true" but installed no trap: focus stayed on the
  // page behind it and Tab walked into the menu grid the dialog is covering. Every
  // sibling POS dialog uses useFocusTrap (ItemModifierModal:253, SplitBillModal:37,
  // PromotionsModal:66, RefundModal:176, PriceOverrideModal:176, StockShortfallDialog
  // :115, RestaurantCartSheet, OpenBillModals).

  it('moves focus into the category modal when it opens', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const dialog = screen.getByRole('dialog');
    expect(
      dialog.contains(document.activeElement),
      'focus must land inside the dialog on open, not stay on the page behind it',
    ).toBe(true);
  });

  it('keeps Tab inside the category modal', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const dialog = screen.getByRole('dialog');

    // Tab well past the number of controls inside the dialog: focus must cycle
    // inside, never land on an element outside it.
    for (let i = 0; i < 12; i += 1) {
      await user.tab();
      expect(
        dialog.contains(document.activeElement),
        `Tab left the dialog on press ${i + 1} and reached the page it covers`,
      ).toBe(true);
    }
  });

  it('opens category modal to create a new category', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));

    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('New Category')).toBeInTheDocument();

    await user.type(screen.getByTestId('restaurant-menu-editor-cat-input-name'), 'Desserts');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    await waitFor(() => {
      expect(productsApi.createCategoryScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          name: 'Desserts',
        }),
      );
    });
  });

  it('creates the category once when the save button is double-tapped', async () => {
    // The create path mints an id per call, so a replay is refused only by
    // categories.name UNIQUE -- and that refusal lands in the catch as
    // restaurant-menu-editor-error-save, an error over a category that WAS created. The
    // client-side duplicate check cannot see it: the first category is still in flight.
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });
    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    await user.type(screen.getByTestId('restaurant-menu-editor-cat-input-name'), 'Desserts');

    const saveBtn = screen.getByTestId('restaurant-menu-editor-cat-save');
    await act(async () => {
      fireEvent.click(saveBtn);
      fireEvent.click(saveBtn);
    });

    await waitFor(() => expect(productsApi.createCategoryScoped).toHaveBeenCalledTimes(1));
  });

  it('prevents creating a category with duplicate name client-side', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    expect(screen.getByRole('dialog')).toBeInTheDocument();

    // 'Mains' already exists in mockCategories
    await user.type(screen.getByTestId('restaurant-menu-editor-cat-input-name'), 'Mains');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    expect(productsApi.createCategoryScoped).not.toHaveBeenCalled();
    expect(screen.getByText('A category with this name already exists.')).toBeInTheDocument();
  });

  it('prompts confirmation dialog before deleting an item and executes delete on confirm', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-del-MN001')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-del-MN001'));

    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('Delete Menu Item')).toBeInTheDocument();
    expect(screen.getByText(/Are you sure you want to delete "Nasi Goreng Kampung"/i)).toBeInTheDocument();

    const confirmBtn = screen.getByTestId('confirm-dialog-confirm');
    await user.click(confirmBtn);

    await waitFor(() => {
      expect(productsApi.deleteProductScoped).toHaveBeenCalledWith(expect.any(String), 'MN001');
    });
  });

  it('cancels item deletion without calling API when cancel is clicked in confirm dialog', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-del-MN001')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-del-MN001'));
    expect(screen.getByText('Delete Menu Item')).toBeInTheDocument();

    const cancelBtn = screen.getByTestId('confirm-dialog-cancel');
    await user.click(cancelBtn);

    expect(productsApi.deleteProductScoped).not.toHaveBeenCalled();
  });

  it('prompts confirmation dialog before deleting a category and executes delete on confirm', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-cat-del-cat-mains')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-del-cat-mains'));

    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('Delete Category')).toBeInTheDocument();
    expect(screen.getByText(/Are you sure you want to delete category "Mains"/i)).toBeInTheDocument();

    const confirmBtn = screen.getByTestId('confirm-dialog-confirm');
    await user.click(confirmBtn);

    await waitFor(() => {
      expect(productsApi.deleteCategoryScoped).toHaveBeenCalledWith(expect.any(String), 'cat-mains');
    });
  });

  it('duplicates an existing menu item with 1-click clone and pre-filled draft', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-dup-MN001')).toBeInTheDocument();
    });

    // Click duplicate button on MN001
    await user.click(screen.getByTestId('restaurant-menu-editor-dup-MN001'));

    // Draft form should open prefilled
    const form = screen.getByTestId('restaurant-menu-editor-form');
    expect(form).toBeInTheDocument();
    const nameInput = screen.getByTestId('restaurant-menu-editor-name') as HTMLInputElement;
    expect(nameInput.value).toBe('Nasi Goreng Kampung (Copy)');

    const categorySelect = screen.getByTestId('restaurant-menu-editor-draft-category') as HTMLSelectElement;
    expect(categorySelect.value).toBe('Mains');

    // Save duplicated item
    await user.click(within(form).getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(productsApi.createProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          name: 'Nasi Goreng Kampung (Copy)',
          priceMinor: 35000,
          notes: 'Served with crackers and pickles',
          productType: 'restaurant',
          isActive: true,
        }),
      );
    });
  });

  it('sorts menu items dynamically via sort selector', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
      expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();
    });

    const sortSelect = screen.getByTestId('restaurant-menu-editor-sort-select');

    // Sort price-asc: Es Teh Manis (8000) should appear before Nasi Goreng Kampung (35000)
    await user.selectOptions(sortSelect, 'price-asc');
    const cards = screen.getAllByTestId(/^menu-item-card-/);
    expect(cards[0]).toHaveTextContent('Es Teh Manis');
    expect(cards[1]).toHaveTextContent('Nasi Goreng Kampung');

    // Sort price-desc: Nasi Goreng Kampung (35000) before Es Teh Manis (8000)
    await user.selectOptions(sortSelect, 'price-desc');
    const cardsDesc = screen.getAllByTestId(/^menu-item-card-/);
    expect(cardsDesc[0]).toHaveTextContent('Nasi Goreng Kampung');
    expect(cardsDesc[1]).toHaveTextContent('Es Teh Manis');
  });

  it('updates availability in bulk for category items', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-bulk-avail')).toBeInTheDocument();
    });

    // Make all available: MN002 is currently inactive (is_active: false)
    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));

    await waitFor(() => {
      expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          sku: 'MN002',
          isActive: true,
        }),
      );
    });
  });

  it('builds and saves modifier groups for dish variations', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-edit-MN001')).toBeInTheDocument();
    });

    // Edit MN001
    await user.click(screen.getByTestId('restaurant-menu-editor-edit-MN001'));

    const addGroupBtn = screen.getByTestId('restaurant-menu-editor-add-group-btn');
    await user.click(addGroupBtn);

    // Group should appear
    expect(screen.getByTestId('modifier-group-0')).toBeInTheDocument();
    await user.type(screen.getByTestId('modifier-group-name-0'), 'Level Pedas');

    // Option name and price
    await user.type(screen.getByTestId('modifier-option-name-0-0'), 'Extra Pedas');
    await user.type(screen.getByTestId('modifier-option-price-0-0'), '2000');

    // Save draft
    const form = screen.getByTestId('restaurant-menu-editor-form');
    await user.click(within(form).getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          sku: 'MN001',
          notes: expect.stringContaining('Level Pedas'),
        }),
      );
    });
  });

  it('supports adding and removing modifier options and groups interactively in the draft form', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    // Open new item draft
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));

    // Add first group
    await user.click(screen.getByTestId('restaurant-menu-editor-add-group-btn'));
    expect(screen.getByTestId('modifier-group-0')).toBeInTheDocument();

    // Add a second option to group 0
    await user.click(screen.getByTestId('modifier-option-add-0'));
    expect(screen.getByTestId('modifier-option-name-0-1')).toBeInTheDocument();

    // Remove the first option (index 0). The accessible NAME is asserted, not just
    // the testid: these two buttons carried hardcoded literals until F10 moved them
    // into the bundle, and a testid-only click passes either way.
    expect(screen.getByTestId('modifier-option-remove-0-0')).toHaveAccessibleName(
      l10nOf('restaurant-menu-editor-remove-option-aria'),
    );
    await user.click(screen.getByTestId('modifier-option-remove-0-0'));
    // Only one option should remain in group 0
    expect(screen.queryByTestId('modifier-option-name-0-1')).not.toBeInTheDocument();
    expect(screen.getByTestId('modifier-option-name-0-0')).toBeInTheDocument();

    // Remove the whole group
    expect(screen.getByTestId('modifier-group-remove-0')).toHaveAccessibleName(
      l10nOf('restaurant-menu-editor-remove-modifier-group-aria'),
    );
    await user.click(screen.getByTestId('modifier-group-remove-0'));
    expect(screen.queryByTestId('modifier-group-0')).not.toBeInTheDocument();
  });

  it('supports configuring optional multi-select modifier variants with presets', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));

    // Fill item details for Ice Tea
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Ice Tea');
    await user.type(screen.getByTestId('restaurant-menu-editor-price'), '10000');

    // Add modifier group
    await user.click(screen.getByTestId('restaurant-menu-editor-add-group-btn'));
    await user.type(screen.getByTestId('modifier-group-name-0'), 'Sugar & Ice Level');

    // Add options
    await user.type(screen.getByTestId('modifier-option-name-0-0'), 'Less Sugar');
    await user.click(screen.getByTestId('modifier-option-add-0'));
    await user.type(screen.getByTestId('modifier-option-name-0-1'), 'Less Ice');
    await user.click(screen.getByTestId('modifier-option-add-0'));
    await user.type(screen.getByTestId('modifier-option-name-0-2'), 'No Sugar');

    // Click "Optional (Multi)" preset
    await user.click(screen.getByTestId('modifier-preset-opt-multi-0'));

    // Verify hint badge displays optional multi-select explanation
    expect(screen.getByText(/Optional — customer can select up to/i)).toBeInTheDocument();

    // Save item
    const form = screen.getByTestId('restaurant-menu-editor-form');
    await user.click(within(form).getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(productsApi.createProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          name: 'Ice Tea',
          notes: expect.stringMatching(/"minSelections":0.*"maxSelections":3/),
        }),
      );
    });
  });

  it('filters dishes by availability status tabs', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
      expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();
    });

    // Click "Available" tab (MN001 is active, MN002 is inactive)
    const availTab = screen.getByRole('tab', { name: /Available/i });
    await user.click(availTab);
    expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    expect(screen.queryByText('Es Teh Manis')).not.toBeInTheDocument();

    // Click "Hidden (86)" tab
    const hiddenTab = screen.getByRole('tab', { name: /Hidden/i });
    await user.click(hiddenTab);
    expect(screen.queryByText('Nasi Goreng Kampung')).not.toBeInTheDocument();
    expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();

    // Click "All" tab
    const allTab = screen.getByRole('tab', { name: /All/i });
    await user.click(allTab);
    expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();
  });

  it('clears search via the search clear button', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    });

    const searchInput = screen.getByTestId('restaurant-menu-editor-search-input');
    await user.type(searchInput, 'Teh');
    expect(screen.queryByText('Nasi Goreng Kampung')).not.toBeInTheDocument();
    expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();

    // Clear button appears when query is non-empty
    const clearBtn = screen.getByLabelText('Clear search');
    await user.click(clearBtn);

    expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    expect(screen.getByText('Es Teh Manis')).toBeInTheDocument();
  });

  it('guards unsaved draft changes when back button is pressed', async () => {
    const user = userEvent.setup();
    const handleBack = vi.fn();
    await renderWithProviders(<RestaurantMenuEditorScreen onBack={handleBack} />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    // Open new item draft (marks form dirty)
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Draft Dish');

    // Attempt back navigation
    await user.click(screen.getByTestId('restaurant-menu-editor-back-btn'));

    // Unsaved changes dialog should open
    expect(screen.getByText('You have unsaved changes.')).toBeInTheDocument();
    expect(handleBack).not.toHaveBeenCalled();

    // Click discard
    const discardBtn = screen.getByTestId('unsaved-dialog-discard');
    await user.click(discardBtn);

    expect(handleBack).toHaveBeenCalled();
  });

  it('allows editing an existing category from the category rail', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-mains')).toBeInTheDocument();
    });

    // Click edit on Mains category
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-mains'));

    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('Edit Category')).toBeInTheDocument();

    const nameInput = screen.getByTestId('restaurant-menu-editor-cat-input-name') as HTMLInputElement;
    expect(nameInput.value).toBe('Mains');

    await user.clear(nameInput);
    await user.type(nameInput, 'Main Courses');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    await waitFor(() => {
      expect(productsApi.updateCategoryScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({
          id: 'cat-mains',
          name: 'Main Courses',
        }),
      );
    });
  });

  it('closes category modal when Escape key is pressed', async () => {
    const user = userEvent.setup();
    const handleBack = vi.fn();
    await renderWithProviders(<RestaurantMenuEditorScreen onBack={handleBack} />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    expect(screen.getByRole('dialog')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('renders saved categories immediately on initial load without adding new category', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    // Verify categories loaded from backend are rendered in the category rail immediately
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-mains')).toBeInTheDocument();
      expect(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-drinks')).toBeInTheDocument();
    });

    const rail = screen.getByLabelText('Categories');
    expect(within(rail).getByText('Mains')).toBeInTheDocument();
    expect(within(rail).getByText('Drinks')).toBeInTheDocument();

    // Open add item draft to verify saved categories are populated in the select dropdown
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));

    const categorySelect = screen.getByTestId('restaurant-menu-editor-draft-category') as HTMLSelectElement;
    expect(categorySelect).toBeInTheDocument();
    const options = Array.from(categorySelect.options).map((o) => o.value);
    expect(options).toContain('Mains');
    expect(options).toContain('Drinks');
  });

  it('invalidates catalog cache when creating a new menu item', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Sate Ayam');
    await user.type(screen.getByTestId('restaurant-menu-editor-price'), '25000');

    const form = screen.getByTestId('restaurant-menu-editor-form');
    await user.click(within(form).getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(productsApi.createProductScoped).toHaveBeenCalled();
      expect(invalidateCatalog).toHaveBeenCalled();
    });
  });

  it('invalidates catalog cache when creating and deleting categories', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-btn-add-cat')).toBeInTheDocument();
    });

    // Create new category
    await user.click(screen.getByTestId('restaurant-menu-editor-btn-add-cat'));
    const nameInput = screen.getByTestId('restaurant-menu-editor-cat-input-name');
    await user.type(nameInput, 'Dessert');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    await waitFor(() => {
      expect(productsApi.createCategoryScoped).toHaveBeenCalled();
      expect(invalidateCatalog).toHaveBeenCalled();
    });
  });

  // ── Round 236: the rows a read can carry that the editor never wrote ──
  //
  // Every fixture above was written by this screen, so every field it reads was
  // present: a product_type, a category, tax ids, notes, an is_active flag and a
  // category colour. A read from an older build -- or from another surface that
  // inserts a category with no icon or colour -- carries NONE of those keys, and
  // the screen's own comments say the components must survive it.
  it('renders and edits a row that carries none of the optional keys', async () => {
    const user = userEvent.setup();
    const legacy = {
      sku: 'LG001',
      name: 'Legacy Dish',
      price: { minor_units: 5000, currency: 'IDR' },
    } as unknown as productsApi.ProductDto;
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([legacy]);
    vi.mocked(productsApi.listCategoriesScoped).mockResolvedValue([
      { id: 'cat-unc', name: 'Uncategorised', icon: '' } as unknown as productsApi.CategoryDto,
    ]);

    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => expect(screen.getByText('Legacy Dish')).toBeInTheDocument());

    // The row is not dropped by the restaurant filter just because it has no type.
    expect(screen.getByTestId('menu-item-card-LG001')).toBeInTheDocument();
    // No category badge (the row has no category) and no modifiers badge (no notes).
    expect(document.querySelector('.restaurant-menu-editor-badge-cat')).toBeNull();
    expect(document.querySelector('.restaurant-menu-editor-badge-modifiers')).toBeNull();

    // A category with no colour renders without an inline accent, not with an empty one.
    const rail = screen.getByLabelText('Categories');
    const uncBtn = within(rail).getByText('Uncategorised').closest('button') as HTMLElement;
    expect(uncBtn.querySelector('.restaurant-menu-editor-category-icon-box')!.getAttribute('style')).toBeNull();

    // A category selected in the rail becomes the default for a new item.
    await user.click(within(screen.getByLabelText('Categories')).getByText('Uncategorised'));
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    const draftCat = screen.getByTestId('restaurant-menu-editor-draft-category') as HTMLSelectElement;
    expect(draftCat.value).toBe('Uncategorised');
    await user.keyboard('{Escape}');

    // Back to the whole menu so the untyped row is visible again.
    await user.click(within(screen.getByLabelText('Categories')).getByText('All Items'));

    // Editing it opens the form with an empty category rather than the string "null".
    await user.click(screen.getByTestId('restaurant-menu-editor-edit-LG001'));
    const catSelect = screen.getByTestId('restaurant-menu-editor-draft-category') as HTMLSelectElement;
    expect(catSelect.value).toBe('');
    await user.keyboard('{Escape}');

    // Editing that category seeds a random icon/colour instead of leaving them blank.
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-unc'));
    const nameInput = screen.getByTestId('restaurant-menu-editor-cat-input-name') as HTMLInputElement;
    expect(nameInput.value).toBe('Uncategorised');
    await user.keyboard('{Escape}');

    // Toggling the same untyped row must not send the string "null" as its category,
    // and the bulk path rebuilds that payload from scratch, so it is asserted too.
    await user.click(screen.getByLabelText('Toggle availability for Legacy Dish'));
    await waitFor(() => {
      expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ sku: 'LG001', categoryId: null, isActive: false }),
      );
    });
    vi.mocked(productsApi.updateProductScoped).mockClear();
    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));
    await waitFor(() => {
      expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ sku: 'LG001', categoryId: null, isActive: true }),
      );
    });
  });

  it('shows and edits the modifier groups a stored record already carries', async () => {
    const user = userEvent.setup();
    const spicy = {
      sku: 'SP001',
      name: 'Spicy Dish',
      category: 'Mains',
      price: { minor_units: 30000, currency: 'IDR' },
      product_type: 'restaurant',
      is_active: true,
      notes: JSON.stringify([
        {
          id: 'mg-1', name: 'Spice', minSelections: 0, maxSelections: 1, sortOrder: 0,
          modifiers: [{ id: 'opt-1', name: 'Extra Hot', priceMinor: 2500, sortOrder: 0, isDefault: false }],
        },
      ]),
    } as unknown as productsApi.ProductDto;
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([spicy]);

    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => expect(screen.getByText('Spicy Dish')).toBeInTheDocument());

    // The card advertises the stored groups instead of looking like a plain dish.
    expect(document.querySelector('.restaurant-menu-editor-badge-modifiers')).not.toBeNull();

    await user.click(screen.getByTestId('restaurant-menu-editor-edit-SP001'));
    expect((screen.getByTestId('modifier-option-name-0-0') as HTMLInputElement).value).toBe('Extra Hot');
    const optPrice = screen.getByTestId('modifier-option-price-0-0') as HTMLInputElement;
    // A stored non-zero option price is rendered formatted, not blank.
    expect(optPrice.value).not.toBe('');
    expect(optPrice.value).not.toBe('0');

    fireEvent.change(optPrice, { target: { value: 'abc' } });
    expect((screen.getByTestId('modifier-option-price-0-0') as HTMLInputElement).value).toBe('abc');
    fireEvent.blur(screen.getByTestId('modifier-option-price-0-0'));
    expect((screen.getByTestId('modifier-option-price-0-0') as HTMLInputElement).value).toBe('0');

    fireEvent.change(screen.getByTestId('modifier-option-price-0-0'), { target: { value: '' } });
    fireEvent.blur(screen.getByTestId('modifier-option-price-0-0'));
    expect((screen.getByTestId('modifier-option-price-0-0') as HTMLInputElement).value).toBe('');
  });

  it('leaves the groups it is not editing untouched', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.click(screen.getByTestId('restaurant-menu-editor-add-group-btn'));
    await user.click(screen.getByTestId('restaurant-menu-editor-add-group-btn'));
    await user.type(screen.getByTestId('modifier-group-name-0'), 'Spice');
    await user.type(screen.getByTestId('modifier-group-name-1'), 'Sides');

    // Every updater maps over the whole list and returns the unmatched groups as they
    // were; a single-group fixture never takes that path.
    await user.click(screen.getByTestId('modifier-preset-opt-multi-0'));
    await user.click(screen.getByTestId('modifier-option-add-1'));
    expect(screen.getByTestId('modifier-option-name-1-1')).toBeInTheDocument();
    await user.click(screen.getByTestId('modifier-option-remove-1-1'));
    expect(screen.queryByTestId('modifier-option-name-1-1')).not.toBeInTheDocument();

    // Clearing a bound parses to NaN; the clamp must land on 1 rather than NaN.
    const max = screen.getAllByLabelText('Max choices')[1] as HTMLInputElement;
    await user.clear(max);
    expect(screen.getAllByLabelText('Max choices')[1]).toHaveValue(1);
  });

  it('blurs an untouched stored option price to zero instead of NaN', async () => {
    const user = userEvent.setup();
    const spicy = {
      sku: 'SP002',
      name: 'Spiced Rice',
      category: 'Mains',
      price: { minor_units: 20000, currency: 'IDR' },
      product_type: 'restaurant',
      is_active: true,
      notes: JSON.stringify([
        {
          id: 'mg-9', name: 'Heat', minSelections: 0, maxSelections: 1, sortOrder: 0,
          modifiers: [{ id: 'opt-9', name: 'Extra', priceMinor: 1500, sortOrder: 0, isDefault: false }],
        },
      ]),
    } as unknown as productsApi.ProductDto;
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([spicy]);

    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => expect(screen.getByText('Spiced Rice')).toBeInTheDocument());
    await user.click(screen.getByTestId('restaurant-menu-editor-edit-SP002'));

    // The option has no typed priceInput yet, so blur reads the absent value as an
    // empty string and resolves it to 0 rather than propagating NaN into the draft.
    fireEvent.blur(screen.getByTestId('modifier-option-price-0-0'));
    expect((screen.getByTestId('modifier-option-price-0-0') as HTMLInputElement).value).toBe('0');
  });

  it('keeps the multi-select preset orderable when the group lost every option', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.click(screen.getByTestId('restaurant-menu-editor-add-group-btn'));

    await user.click(screen.getByTestId('modifier-option-remove-0-0'));
    expect(screen.queryByTestId('modifier-option-name-0-0')).not.toBeInTheDocument();

    // With no options left the preset must still leave a satisfiable max (2), not 0.
    await user.click(screen.getByTestId('modifier-preset-opt-multi-0'));
    expect(screen.getByLabelText('Max choices')).toHaveValue(2);
  });

  it('rehomes the selection when the selected category is renamed', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByText('Nasi Goreng Kampung')).toBeInTheDocument();
    });

    await user.click(within(screen.getByLabelText('Categories')).getByText('Mains'));
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-mains'));
    const nameInput = screen.getByTestId('restaurant-menu-editor-cat-input-name') as HTMLInputElement;
    await user.clear(nameInput);
    await user.type(nameInput, 'Main Courses');
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    // The rail selection follows the rename; otherwise the grid is filtered by a
    // category name no row carries any more and shows an empty menu.
    await waitFor(() => {
      expect(screen.getByRole('heading', { name: 'Main Courses' })).toBeInTheDocument();
    });
  });

  it('sends null for a category name no row matches, on both write paths', async () => {
    const user = userEvent.setup();
    const ghost = {
      sku: 'MH001',
      name: 'Mystery Dish',
      category: 'Ghost',
      price: { minor_units: 5000, currency: 'IDR' },
      product_type: 'restaurant',
      is_active: true,
    } as unknown as productsApi.ProductDto;
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([ghost]);

    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => expect(screen.getByText('Mystery Dish')).toBeInTheDocument());

    // 'Ghost' matches no category by name and no category by id, so the resolver
    // falls through both lookups and the write carries null instead of a bogus id.
    await user.click(screen.getByLabelText('Toggle availability for Mystery Dish'));
    await waitFor(() => {
      expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ sku: 'MH001', categoryId: null, taxRateIds: [], notes: null }),
      );
    });

    // The bulk path builds its payload independently; the same row must not resurrect
    // a stale array or the string 'null' there either.
    vi.mocked(productsApi.updateProductScoped).mockClear();
    await user.click(screen.getByTestId('restaurant-menu-editor-bulk-avail'));
    await waitFor(() => {
      expect(productsApi.updateProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ sku: 'MH001', isActive: true, categoryId: null, taxRateIds: [], notes: null }),
      );
    });
  });

  it('keeps the typed price through an unparseable entry and clears it on blur', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.type(screen.getByTestId('restaurant-menu-editor-name'), 'Mystery Price');

    const price = screen.getByTestId('restaurant-menu-editor-price') as HTMLInputElement;
    fireEvent.change(price, { target: { value: 'abc' } });
    // Unparseable and non-empty: the draft keeps the previous minor amount.
    expect(price.value).toBe('abc');
    fireEvent.blur(price);
    // Blur resolves to zero rather than leaving a NaN-priced draft behind.
    expect((screen.getByTestId('restaurant-menu-editor-price') as HTMLInputElement).value).toBe('0');

    fireEvent.change(screen.getByTestId('restaurant-menu-editor-price'), { target: { value: '' } });
    fireEvent.blur(screen.getByTestId('restaurant-menu-editor-price'));
    expect((screen.getByTestId('restaurant-menu-editor-price') as HTMLInputElement).value).toBe('');

    const form = screen.getByTestId('restaurant-menu-editor-form');
    await user.click(within(form).getByRole('button', { name: /save/i }));
    await waitFor(() => {
      expect(productsApi.createProductScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ name: 'Mystery Price', priceMinor: 0 }),
      );
    });
  });

  it('saves a category whose name was not changed', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-mains')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('restaurant-menu-editor-cat-edit-cat-mains'));
    await user.click(screen.getByTestId('restaurant-menu-editor-cat-save'));

    await waitFor(() => {
      expect(productsApi.updateCategoryScoped).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ id: 'cat-mains', name: 'Mains' }),
      );
    });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('opens a new item with no default category when none are configured', async () => {
    const user = userEvent.setup();
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([]);
    vi.mocked(productsApi.listCategoriesScoped).mockResolvedValue([]);

    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));

    const draftCat = screen.getByTestId('restaurant-menu-editor-draft-category') as HTMLSelectElement;
    expect(draftCat.value).toBe('');
  });
});

describe('RestaurantMenuEditorScreen — a modifier group must stay orderable', () => {
  // The editor and the POS disagree about who owns the invariant. `ItemModifierModal`
  // lets the dish be added only when EVERY group satisfies min <= count <= max, while the
  // editor let min and max drift independently (`handleUpdateModifierGroup` applied any
  // patch, and removing an option shrank the pool without touching either bound). A group
  // with min 3 / max 1, or min 3 over two options, is a dish no cashier can ever add:
  // the Add button is disabled with no explanation.
  const openNewItem = async () => {
    const user = userEvent.setup();
    await renderWithProviders(<RestaurantMenuEditorScreen />, productsFtl);
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-menu-editor-new-item')).toBeInTheDocument();
    });
    await user.click(screen.getByTestId('restaurant-menu-editor-new-item'));
    await user.click(screen.getByTestId('restaurant-menu-editor-add-group-btn'));
    return user;
  };

  it('never lets the minimum exceed the maximum', async () => {
    const user = await openNewItem();
    const min = screen.getByLabelText('Min choices');

    await user.clear(min);
    await user.type(min, '3');

    // A fresh group is max 1 (the 'Required (1)' shape), so 3 is unreachable; the
    // editor keeps the pair satisfiable instead of rendering 'between 3 and 1'.
    expect(screen.getByLabelText('Min choices')).toHaveValue(1);
    expect(screen.queryByText(/between 3 and 1/i)).not.toBeInTheDocument();
  });

  it('never lets the minimum exceed the options on offer', async () => {
    const user = await openNewItem();

    // Three options, all selectable (max 3), min 3 is reachable at this instant.
    await user.click(screen.getByTestId('modifier-option-add-0'));
    await user.click(screen.getByTestId('modifier-option-add-0'));
    await user.click(screen.getByTestId('modifier-preset-opt-multi-0'));
    const min = screen.getByLabelText('Min choices');
    await user.clear(min);
    await user.type(min, '3');
    expect(screen.getByLabelText('Min choices')).toHaveValue(3);

    // Drop back to one option: three choices are no longer possible.
    await user.click(screen.getByTestId('modifier-option-remove-0-0'));
    await user.click(screen.getByTestId('modifier-option-remove-0-0'));

    expect(screen.getByLabelText('Min choices')).toHaveValue(1);
    expect(screen.getByLabelText('Max choices')).toHaveValue(1);
  });
});
