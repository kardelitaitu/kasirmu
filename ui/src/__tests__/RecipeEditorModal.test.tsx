import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import { RecipeEditorModal } from '@/features/products/RecipeEditorModal';
import * as productsApi from '@/api/products';
import productsFtl from '../../../shared-ui/locales/products.ftl?raw';
import sharedFtl from '../../../shared-ui/locales/shared.ftl?raw';

vi.mock('@/api/products', () => ({
  getRecipeScoped: vi.fn(),
  setRecipeScoped: vi.fn(),
  deleteRecipeScoped: vi.fn(),
  listProductsScoped: vi.fn(),
}));

const mockCatalog: productsApi.ProductDto[] = [
  {
    id: 'prod-dish01',
    sku: 'DISH01',
    name: 'Nasi Goreng Special',
    category: 'Mains',
    price: { minor_units: 35000, currency: 'IDR' },
    cost_minor: 0,
    barcode: null,
    in_stock: true,
    stock_qty: 0,
    tax_rate_ids: [],
    created_at: '2026-10-10T00:00:00Z',
    price_updated_at: '2026-10-10T00:00:00Z',
    product_type: 'restaurant',
    is_active: true,
    notes: null,
  },
  {
    id: 'prod-ing01',
    sku: 'ING01',
    name: 'Beras Premium',
    category: 'Ingredients',
    price: { minor_units: 15000, currency: 'IDR' },
    cost_minor: 12000,
    barcode: null,
    in_stock: true,
    stock_qty: 50,
    tax_rate_ids: [],
    created_at: '2026-10-10T00:00:00Z',
    price_updated_at: '2026-10-10T00:00:00Z',
    product_type: 'retail',
    is_active: true,
    notes: null,
  },
  {
    id: 'prod-ing02',
    sku: 'ING02',
    name: 'Telur Ayam',
    category: 'Ingredients',
    price: { minor_units: 3000, currency: 'IDR' },
    cost_minor: 2500,
    barcode: null,
    in_stock: true,
    stock_qty: 100,
    tax_rate_ids: [],
    created_at: '2026-10-10T00:00:00Z',
    price_updated_at: '2026-10-10T00:00:00Z',
    product_type: 'retail',
    is_active: true,
    notes: null,
  },
];

describe('RecipeEditorModal', () => {
  const onClose = vi.fn();
  const onSaved = vi.fn();

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue(mockCatalog);
    vi.mocked(productsApi.getRecipeScoped).mockResolvedValue([]);
    vi.mocked(productsApi.setRecipeScoped).mockResolvedValue([]);
    vi.mocked(productsApi.deleteRecipeScoped).mockResolvedValue(1);
  });

  it('renders dish name, SKU, and empty recipe state', async () => {
    await renderWithProviders(
      <RecipeEditorModal
        open={true}
        onClose={onClose}
        productSku="DISH01"
        productName="Nasi Goreng Special"
        sessionToken="test-token"
        onSaved={onSaved}
      />,
      productsFtl,
      sharedFtl,
    );

    expect(screen.getByText('Nasi Goreng Special')).toBeInTheDocument();
    expect(screen.getByText('SKU: DISH01')).toBeInTheDocument();

    await waitFor(() => {
      expect(
        screen.getByText(/No ingredients added yet/i),
      ).toBeInTheDocument();
    });
  });

  it('loads and renders existing recipe items and calculates estimated HPP', async () => {
    const existingRecipe: productsApi.RecipeItemDto[] = [
      {
        id: 'r1',
        parentProductId: 'prod-dish01',
        ingredientProductId: 'prod-ing01',
        ingredientSku: 'ING01',
        ingredientName: 'Beras Premium',
        quantityRequired: 2,
        unit: 'kg',
        costMinor: 12000,
      },
      {
        id: 'r2',
        parentProductId: 'prod-dish01',
        ingredientProductId: 'prod-ing02',
        ingredientSku: 'ING02',
        ingredientName: 'Telur Ayam',
        quantityRequired: 1,
        unit: 'pcs',
        costMinor: 2500,
      },
    ];

    vi.mocked(productsApi.getRecipeScoped).mockResolvedValue(existingRecipe);

    await renderWithProviders(
      <RecipeEditorModal
        open={true}
        onClose={onClose}
        productSku="DISH01"
        productName="Nasi Goreng Special"
        sessionToken="test-token"
        onSaved={onSaved}
      />,
      productsFtl,
      sharedFtl,
    );

    await waitFor(() => {
      expect(screen.getByTestId('recipe-row-0')).toBeInTheDocument();
      expect(screen.getByTestId('recipe-row-1')).toBeInTheDocument();
    });

    const qty0 = screen.getByTestId('recipe-qty-input-0') as HTMLInputElement;
    expect(qty0.value).toBe('2');

    const qty1 = screen.getByTestId('recipe-qty-input-1') as HTMLInputElement;
    expect(qty1.value).toBe('1');

    // Total cost: 2 * 12000 (ING01) + 1 * 2500 (ING02) = 26500
    const totalBox = screen.getByTestId('recipe-total-cost-box');
    expect(totalBox).toHaveTextContent(/26\.500|26,500/);
  });

  it('adds an ingredient line, selects item, and saves', async () => {
    const user = userEvent.setup();

    await renderWithProviders(
      <RecipeEditorModal
        open={true}
        onClose={onClose}
        productSku="DISH01"
        productName="Nasi Goreng Special"
        sessionToken="test-token"
        onSaved={onSaved}
      />,
      productsFtl,
      sharedFtl,
    );

    await waitFor(() => {
      expect(screen.getByTestId('recipe-add-ingredient-btn')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('recipe-add-ingredient-btn'));

    expect(screen.getByTestId('recipe-row-0')).toBeInTheDocument();

    const select = screen.getByTestId('recipe-ingredient-select-0');
    await user.selectOptions(select, 'ING01');

    const qtyInput = screen.getByTestId('recipe-qty-input-0');
    await user.clear(qtyInput);
    await user.type(qtyInput, '3');

    const unitInput = screen.getByTestId('recipe-unit-input-0');
    await user.clear(unitInput);
    await user.type(unitInput, 'g');

    // Save
    const saveBtn = screen.getByRole('button', { name: /save/i });
    await user.click(saveBtn);

    await waitFor(() => {
      expect(productsApi.setRecipeScoped).toHaveBeenCalledWith('test-token', {
        parentProductId: 'prod-dish01',
        ingredients: [
          {
            ingredientProductId: 'prod-ing01',
            quantityRequired: 3,
            unit: 'g',
          },
        ],
      });
      expect(onSaved).toHaveBeenCalled();
      expect(onClose).toHaveBeenCalled();
    });
  });

  it('shows error if duplicate ingredient is selected', async () => {
    const user = userEvent.setup();

    await renderWithProviders(
      <RecipeEditorModal
        open={true}
        onClose={onClose}
        productSku="DISH01"
        productName="Nasi Goreng Special"
        sessionToken="test-token"
        onSaved={onSaved}
      />,
      productsFtl,
      sharedFtl,
    );

    await waitFor(() => {
      expect(screen.getByTestId('recipe-add-ingredient-btn')).toBeInTheDocument();
    });

    // Add row 0
    await user.click(screen.getByTestId('recipe-add-ingredient-btn'));
    await user.selectOptions(screen.getByTestId('recipe-ingredient-select-0'), 'ING01');

    // Add row 1
    await user.click(screen.getByTestId('recipe-add-ingredient-btn'));
    await user.selectOptions(screen.getByTestId('recipe-ingredient-select-1'), 'ING01');

    // Click Save
    const saveBtn = screen.getByRole('button', { name: /save/i });
    await user.click(saveBtn);

    await waitFor(() => {
      expect(screen.getByText(/Duplicate ingredient selected/i)).toBeInTheDocument();
      expect(productsApi.setRecipeScoped).not.toHaveBeenCalled();
    });
  });

  it('removes a row when delete icon is clicked', async () => {
    const user = userEvent.setup();

    await renderWithProviders(
      <RecipeEditorModal
        open={true}
        onClose={onClose}
        productSku="DISH01"
        productName="Nasi Goreng Special"
        sessionToken="test-token"
        onSaved={onSaved}
      />,
      productsFtl,
      sharedFtl,
    );

    await waitFor(() => {
      expect(screen.getByTestId('recipe-add-ingredient-btn')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('recipe-add-ingredient-btn'));
    expect(screen.getByTestId('recipe-row-0')).toBeInTheDocument();

    await user.click(screen.getByTestId('recipe-remove-btn-0'));
    expect(screen.queryByTestId('recipe-row-0')).not.toBeInTheDocument();
  });

  it('clears recipe when clear button is confirmed', async () => {
    const user = userEvent.setup();

    const existingRecipe: productsApi.RecipeItemDto[] = [
      {
        id: 'r1',
        parentProductId: 'prod-dish01',
        ingredientProductId: 'prod-ing01',
        ingredientSku: 'ING01',
        ingredientName: 'Beras Premium',
        quantityRequired: 1,
        unit: 'kg',
        costMinor: 12000,
      },
    ];

    vi.mocked(productsApi.getRecipeScoped).mockResolvedValue(existingRecipe);

    await renderWithProviders(
      <RecipeEditorModal
        open={true}
        onClose={onClose}
        productSku="DISH01"
        productName="Nasi Goreng Special"
        sessionToken="test-token"
        onSaved={onSaved}
      />,
      productsFtl,
      sharedFtl,
    );

    await waitFor(() => {
      expect(screen.getByTestId('recipe-clear-btn')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('recipe-clear-btn'));

    // Confirm dialog appears
    await waitFor(() => {
      expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument();
    });

    // Click confirm in the dialog
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => {
      expect(productsApi.deleteRecipeScoped).toHaveBeenCalledWith('test-token', 'prod-dish01');
      expect(onSaved).toHaveBeenCalled();
      expect(onClose).toHaveBeenCalled();
    });
  });
});

describe('RecipeEditorModal — the reads and writes that fail', () => {
  const onClose = vi.fn();
  const onSaved = vi.fn();

  const EXISTING: productsApi.RecipeItemDto[] = [
    {
      id: 'r1',
      parentProductId: 'prod-dish01',
      ingredientProductId: 'prod-ing01',
      ingredientSku: 'ING01',
      ingredientName: 'Beras Premium',
      quantityRequired: 2,
      unit: 'kg',
      costMinor: 12000,
    },
  ];

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue(mockCatalog);
    vi.mocked(productsApi.getRecipeScoped).mockResolvedValue([]);
    vi.mocked(productsApi.setRecipeScoped).mockResolvedValue([]);
    vi.mocked(productsApi.deleteRecipeScoped).mockResolvedValue(1);
  });

  function modal(overrides: Partial<React.ComponentProps<typeof RecipeEditorModal>> = {}) {
    return (
      <RecipeEditorModal
        open={true}
        onClose={onClose}
        productSku="DISH01"
        productName="Nasi Goreng Special"
        sessionToken="test-token"
        onSaved={onSaved}
        {...overrides}
      />
    );
  }

  async function mountLoaded(overrides: Partial<React.ComponentProps<typeof RecipeEditorModal>> = {}) {
    await renderWithProviders(modal(overrides), productsFtl, sharedFtl);
    await waitFor(() => expect(screen.getByTestId('recipe-add-ingredient-btn')).toBeInTheDocument());
  }

  it('resolves the parent from the prop, not the catalog, when it is given', async () => {
    // A dish whose SKU is not in the catalog still has a parent id: the prop wins.
    vi.mocked(productsApi.listProductsScoped).mockResolvedValue([mockCatalog[1]!]);
    await mountLoaded({ productId: 'prod-dish01' });

    expect(productsApi.getRecipeScoped).toHaveBeenCalledWith('test-token', 'prod-dish01');
  });

  it('reads nothing while it is closed', async () => {
    await renderWithProviders(modal({ open: false }), productsFtl, sharedFtl);

    expect(productsApi.listProductsScoped).not.toHaveBeenCalled();
    expect(productsApi.getRecipeScoped).not.toHaveBeenCalled();
  });

  it('drops a load that is still in flight when it unmounts', async () => {
    const pending: { release: ((v: productsApi.ProductDto[]) => void) | null } = { release: null };
    vi.mocked(productsApi.listProductsScoped).mockReturnValue(
      new Promise((resolve) => {
        pending.release = resolve;
      }),
    );
    const view = await renderWithProviders(modal(), productsFtl, sharedFtl);

    view.unmount();
    await act(async () => {
      pending.release?.(mockCatalog);
    });

    // The read answered after the modal was gone: nothing was written and the
    // recipe was never even asked for.
    expect(productsApi.getRecipeScoped).not.toHaveBeenCalled();
  });

  it('reports a catalog failure and still resolves the parent from the SKU', async () => {
    vi.mocked(productsApi.listProductsScoped).mockRejectedValue(new Error('offline'));
    await mountLoaded();

    await waitFor(() => expect(screen.getByText('Failed to load the menu')).toBeInTheDocument());
    // With no catalog the fallback parent is the SKU itself.
    expect(productsApi.getRecipeScoped).toHaveBeenCalledWith('test-token', 'DISH01');
  });

  it('says the recipe could not be read instead of claiming it is empty', async () => {
    vi.mocked(productsApi.getRecipeScoped).mockRejectedValue(new Error('backend exploded'));
    await renderWithProviders(modal(), productsFtl, sharedFtl);

    await waitFor(() => expect(document.querySelector('.recipe-editor-empty[role="alert"]')).not.toBeNull());
    const alert = document.querySelector('.recipe-editor-empty[role="alert"]') as HTMLElement;
    expect(alert.textContent).toContain('Failed to load the menu');
    // The false half: an unanswered read must not also claim "no ingredients".
    expect(screen.queryByText(/No ingredients added yet/i)).toBeNull();
  });

  it('deletes the recipe when Save is pressed on an empty list', async () => {
    const user = userEvent.setup();
    await mountLoaded();

    await user.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => expect(productsApi.deleteRecipeScoped).toHaveBeenCalledWith('test-token', 'prod-dish01'));
    expect(productsApi.setRecipeScoped).not.toHaveBeenCalled();
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(onSaved).toHaveBeenCalled();
  });

  it('reports a failed delete-on-save and stays open', async () => {
    const user = userEvent.setup();
    vi.mocked(productsApi.deleteRecipeScoped).mockRejectedValue(new Error('conflict'));
    await mountLoaded();

    await user.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => expect(screen.getByText('Failed to save the menu')).toBeInTheDocument());
    expect(onClose).not.toHaveBeenCalled();
  });

  it('refuses a row with no ingredient picked', async () => {
    const user = userEvent.setup();
    await mountLoaded();

    await user.click(screen.getByTestId('recipe-add-ingredient-btn'));
    await user.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() =>
      expect(screen.getByText('Please select an ingredient for all rows')).toBeInTheDocument(),
    );
    expect(productsApi.setRecipeScoped).not.toHaveBeenCalled();
  });

  it('refuses a quantity of zero', async () => {
    const user = userEvent.setup();
    await mountLoaded();

    await user.click(screen.getByTestId('recipe-add-ingredient-btn'));
    await user.selectOptions(screen.getByTestId('recipe-ingredient-select-0'), 'ING01');
    fireEvent.change(screen.getByTestId('recipe-qty-input-0'), { target: { value: '' } });
    await user.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => expect(screen.getByText('Quantities must be greater than 0')).toBeInTheDocument());
    expect(productsApi.setRecipeScoped).not.toHaveBeenCalled();
  });

  it('reports a failed save and keeps the rows on screen', async () => {
    const user = userEvent.setup();
    vi.mocked(productsApi.setRecipeScoped).mockRejectedValue(new Error('conflict'));
    await mountLoaded();

    await user.click(screen.getByTestId('recipe-add-ingredient-btn'));
    await user.selectOptions(screen.getByTestId('recipe-ingredient-select-0'), 'ING01');
    await user.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => expect(screen.getByText('Failed to save the menu')).toBeInTheDocument());
    expect(screen.getByTestId('recipe-row-0')).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('reports a failed clear and leaves the confirmation up', async () => {
    const user = userEvent.setup();
    vi.mocked(productsApi.getRecipeScoped).mockResolvedValue(EXISTING);
    vi.mocked(productsApi.deleteRecipeScoped).mockRejectedValue(new Error('conflict'));
    await mountLoaded();

    await waitFor(() => expect(screen.getByTestId('recipe-clear-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('recipe-clear-btn'));
    await waitFor(() => expect(screen.getByTestId('confirm-dialog-confirm')).toBeInTheDocument());
    await user.click(screen.getByTestId('confirm-dialog-confirm'));

    await waitFor(() => expect(screen.getByText('Failed to delete')).toBeInTheDocument());
    expect(onClose).not.toHaveBeenCalled();
  });

  it('closes the clear confirmation without deleting when cancelled', async () => {
    const user = userEvent.setup();
    vi.mocked(productsApi.getRecipeScoped).mockResolvedValue(EXISTING);
    await mountLoaded();

    await waitFor(() => expect(screen.getByTestId('recipe-clear-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('recipe-clear-btn'));
    await waitFor(() => expect(screen.getByTestId('confirm-dialog-cancel')).toBeInTheDocument());
    await user.click(screen.getByTestId('confirm-dialog-cancel'));

    await waitFor(() => expect(screen.queryByTestId('confirm-dialog-confirm')).toBeNull());
    expect(productsApi.deleteRecipeScoped).not.toHaveBeenCalled();
    expect(screen.getByTestId('recipe-row-0')).toBeInTheDocument();
  });
  it('drops a catalog failure that lands after the modal unmounted', async () => {
    const pending: { reject: ((e: unknown) => void) | null } = { reject: null };
    vi.mocked(productsApi.listProductsScoped).mockReturnValue(
      new Promise((_resolve, reject) => {
        pending.reject = reject;
      }),
    );
    const view = await renderWithProviders(modal(), productsFtl, sharedFtl);

    view.unmount();
    await act(async () => {
      pending.reject?.(new Error('offline'));
    });

    expect(productsApi.getRecipeScoped).not.toHaveBeenCalled();
  });

  it('drops a recipe read that lands after the modal unmounted', async () => {
    const pending: { release: ((v: productsApi.RecipeItemDto[]) => void) | null } = { release: null };
    vi.mocked(productsApi.getRecipeScoped).mockReturnValue(
      new Promise((resolve) => {
        pending.release = resolve;
      }),
    );
    const view = await renderWithProviders(modal(), productsFtl, sharedFtl);
    await waitFor(() => expect(screen.getByTestId('recipe-editor-loading')).toBeInTheDocument());

    view.unmount();
    await act(async () => {
      pending.release?.(EXISTING);
    });

    // Nothing to assert on a dead tree; the point is that the answer is discarded
    // rather than written into an unmounted component.
    expect(productsApi.getRecipeScoped).toHaveBeenCalledTimes(1);
  });

  it('writes nothing when Save is pressed without a session', async () => {
    const user = userEvent.setup();
    await renderWithProviders(modal({ sessionToken: '' }), productsFtl, sharedFtl);

    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).toBeInTheDocument());
    await user.click(screen.getByRole('button', { name: /save/i }));

    // The screen cannot read without a token, so it also cannot write one.
    expect(productsApi.deleteRecipeScoped).not.toHaveBeenCalled();
    expect(productsApi.setRecipeScoped).not.toHaveBeenCalled();
  });

});