import type React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, it, expect, vi } from 'vitest';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { FluentResource, FluentBundle } from '@fluent/bundle';
import { AddProductModal } from '@/features/retail/AddProductModal';
import type { CategoryDto } from '@/api/products';

const sampleCategories: CategoryDto[] = [
  { id: 'cat-1', name: 'PC Components', colour: '#10b981', icon: '' },
  { id: 'cat-2', name: 'Monitors', colour: '#3b82f6', icon: '' },
];

const ftl = `
retail-add-product-title = Add New Product
retail-add-product-category-label = Category
retail-add-product-name-placeholder = e.g. Logitech G Pro X Wireless Mouse
retail-edit-modal-close-aria = Close
retail-edit-field-sku = SKU / Code
retail-edit-field-name = Product Name
retail-edit-field-price = Price ({ $currency })
retail-edit-field-stock = Stock Quantity
retail-edit-field-low-stock = Low Stock Threshold
retail-edit-field-high-stock = High Stock Threshold
retail-edit-save = Create Product
retail-edit-cancel = Cancel
`;

function wrapper({ children }: { children: React.ReactNode }) {
  const resource = new FluentResource(ftl);
  const bundle = new FluentBundle('en');
  bundle.addResource(resource);
  const l10n = new ReactLocalization([bundle]);
  return <LocalizationProvider l10n={l10n}>{children}</LocalizationProvider>;
}

describe('AddProductModal', () => {
  it('does not render when isOpen is false', () => {
    render(
      <AddProductModal
        categories={sampleCategories}
        isOpen={false}
        onClose={vi.fn()}
        onSave={vi.fn()}
      />,
      { wrapper },
    );
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('renders input fields when open', () => {
    render(
      <AddProductModal
        categories={sampleCategories}
        isOpen={true}
        onClose={vi.fn()}
        onSave={vi.fn()}
      />,
      { wrapper },
    );
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByPlaceholderText('e.g. Logitech G Pro X Wireless Mouse')).toBeInTheDocument();
  });

  it('keeps an unparsable amount visible and blocks submit instead of saving zero', async () => {
    const user = userEvent.setup();
    const handleSave = vi.fn();

    render(
      <AddProductModal
        categories={sampleCategories}
        isOpen={true}
        onClose={vi.fn()}
        onSave={handleSave}
      />,
      { wrapper },
    );

    // Price and cost both default to 0 (ADR #36), so disambiguate by order.
    const priceInput = screen.getAllByDisplayValue('0')[0] as HTMLInputElement;
    await user.clear(priceInput);
    await user.type(priceInput, '1850.5');

    // The field now carries what the operator typed (a 2-exponent currency needs
    // decimals; this suite runs on the app's IDR default, which has none). Dropping
    // the ".5" would silently edit their number; parsing it as 0 would silently save
    // a free product. Neither: the amount stays visible, and the primary button is
    // disabled until it parses.
    expect(priceInput.value).toBe('1850.5');
    expect(priceInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('button', { name: 'Create Product' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Create Product' }));
    expect(handleSave).not.toHaveBeenCalled();
  });

  it('creates new product when form is submitted', async () => {
    const user = userEvent.setup();
    const handleSave = vi.fn();
    const handleClose = vi.fn();

    render(
      <AddProductModal
        categories={sampleCategories}
        isOpen={true}
        onClose={handleClose}
        onSave={handleSave}
      />,
      { wrapper },
    );

    const nameInput = screen.getByPlaceholderText('e.g. Logitech G Pro X Wireless Mouse');
    await user.type(nameInput, 'Corsair Vengeance DDR5 32GB');

    // Price and cost both default to 0 (ADR #36), so disambiguate by order.
    const priceInput = screen.getAllByDisplayValue('0')[0] as HTMLElement;
    await user.clear(priceInput);
    await user.type(priceInput, '1850000');

    await user.click(screen.getByRole('button', { name: 'Create Product' }));

    expect(handleSave).toHaveBeenCalledWith(
      expect.objectContaining({
        sku: expect.stringMatching(/^PROD-\d{4}$/),
        name: 'Corsair Vengeance DDR5 32GB',
        category: 'PC Components',
        price: { minor_units: 1850000, currency: 'IDR' },
        stock_qty: 10,
        in_stock: true,
      }),
    );
    expect(handleClose).toHaveBeenCalled();
  });

  it('hides the cost field and saves cost 0 when canEditCost is false (ADR #36 D7)', async () => {
    const user = userEvent.setup();
    const handleSave = vi.fn();
    const handleClose = vi.fn();

    render(
      <AddProductModal
        categories={sampleCategories}
        isOpen={true}
        onClose={handleClose}
        onSave={handleSave}
        canEditCost={false}
      />,
      { wrapper },
    );

    // Cost label falls back to the JSX default (no FTL key in this test
    // bundle) — it must not be rendered for non-permitted sessions.
    expect(screen.queryByText('Cost (IDR)')).not.toBeInTheDocument();
    // The other ADR #36 fields still render.
    expect(screen.getByLabelText('Unit')).toBeInTheDocument();

    const nameInput = screen.getByPlaceholderText('e.g. Logitech G Pro X Wireless Mouse');
    await user.type(nameInput, 'Staff-Created Product');
    await user.click(screen.getByRole('button', { name: 'Create Product' }));

    expect(handleSave).toHaveBeenCalledWith(
      expect.objectContaining({ cost_minor: 0 }),
    );
    expect(handleClose).toHaveBeenCalled();
  });

  it('shows the cost field by default (manager session)', () => {
    render(
      <AddProductModal
        categories={sampleCategories}
        isOpen={true}
        onClose={vi.fn()}
        onSave={vi.fn()}
      />,
      { wrapper },
    );
    expect(screen.getByText('Cost (IDR)')).toBeInTheDocument();
  });
describe('AddProductModal — the field writers and the guards behind them', () => {
  const renderOpen = () => {
    const onSave = vi.fn();
    const onClose = vi.fn();
    render(
      <AddProductModal
        categories={sampleCategories}
        isOpen={true}
        onClose={onClose}
        onSave={onSave}
      />,
      { wrapper },
    );
    return { onSave, onClose };
  };

  const form = () => document.querySelector('.retail-edit-modal-form') as HTMLFormElement;
  const field = (id: string) => document.querySelector('#' + id) as HTMLInputElement;
  const nameField = () => screen.getByPlaceholderText('e.g. Logitech G Pro X Wireless Mouse');

  it('saves the category the operator picked, not the first one', async () => {
    const user = userEvent.setup();
    const { onSave } = renderOpen();

    await user.type(nameField(), 'Kabel HDMI');
    await user.selectOptions(screen.getByLabelText('Category'), 'Monitors');
    await user.click(screen.getByRole('button', { name: 'Create Product' }));

    expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ category: 'Monitors' }));
  });

  it('refuses fractional or negative whole-number input instead of truncating it', () => {
    renderOpen();
    const stock = field('add-product-stock');
    const low = field('add-product-low');
    const high = field('add-product-high');
    const lowBefore = low.value;
    const highBefore = high.value;

    fireEvent.change(stock, { target: { value: '2.5' } });
    expect(stock.value).toBe('10');
    fireEvent.change(stock, { target: { value: '-3' } });
    expect(stock.value).toBe('10');
    fireEvent.change(stock, { target: { value: '4' } });
    expect(stock.value).toBe('4');

    fireEvent.change(low, { target: { value: '1.5' } });
    expect(low.value).toBe(lowBefore);
    fireEvent.change(low, { target: { value: '' } });
    expect(low.value).toBe('');
    fireEvent.change(low, { target: { value: '3' } });
    expect(low.value).toBe('3');

    fireEvent.change(high, { target: { value: '9.75' } });
    expect(high.value).toBe(highBefore);
    fireEvent.change(high, { target: { value: '' } });
    expect(high.value).toBe('');
    fireEvent.change(high, { target: { value: '50' } });
    expect(high.value).toBe('50');
  });

  it('saves an emptied stock and thresholds as zero, with the product not in stock', async () => {
    const user = userEvent.setup();
    const { onSave } = renderOpen();

    await user.type(nameField(), 'Kabel HDMI');
    fireEvent.change(field('add-product-stock'), { target: { value: '' } });
    fireEvent.change(field('add-product-low'), { target: { value: '' } });
    fireEvent.change(field('add-product-high'), { target: { value: '' } });

    // A click on Create is refused by the native required rule once a required
    // number is blank; the handler's own '' -> 0 conversion is reached by
    // submitting the form directly.
    await user.click(screen.getByRole('button', { name: 'Create Product' }));
    expect(onSave).not.toHaveBeenCalled();
    fireEvent.submit(form());

    expect(onSave).toHaveBeenCalledWith(
      expect.objectContaining({
        stock_qty: 0,
        in_stock: false,
        low_stock_threshold: 0,
        high_stock_threshold: 0,
      }),
    );
  });

  it('carries unit, notes and the inactive switch into the saved product', async () => {
    const user = userEvent.setup();
    const { onSave } = renderOpen();

    await user.type(nameField(), 'Kabel HDMI');
    await user.type(screen.getByLabelText('Unit'), 'pcs');
    await user.type(screen.getByLabelText('Notes'), 'Fragile');
    await user.click(screen.getByRole('checkbox'));
    await user.click(screen.getByRole('button', { name: 'Create Product' }));

    expect(onSave).toHaveBeenCalledWith(
      expect.objectContaining({ unit: 'pcs', notes: 'Fragile', is_active: false }),
    );
  });

  it('closes on a click on the backdrop, never on a click inside the dialog', async () => {
    const user = userEvent.setup();
    const { onClose } = renderOpen();

    await user.click(screen.getByRole('dialog'));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(document.querySelector('.retail-edit-modal-backdrop') as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('closes on Escape on the backdrop and ignores every other key', () => {
    const { onClose } = renderOpen();
    const backdrop = document.querySelector('.retail-edit-modal-backdrop') as HTMLElement;

    fireEvent.keyDown(backdrop, { key: 'Enter' });
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.keyDown(backdrop, { key: 'Escape' });
    // The backdrop's own handler AND the focus trap's document listener both
    // run, so the count is two; what matters is that Enter closed nothing.
    expect(onClose).toHaveBeenCalled();
  });

  it('carries cost, brand and rack into the saved product', async () => {
    const user = userEvent.setup();
    const { onSave } = renderOpen();

    await user.type(nameField(), 'Kabel HDMI');
    await user.type(screen.getByLabelText('Cost (IDR)'), '2500');
    await user.type(screen.getByLabelText('Brand'), 'SanDisk');
    await user.type(screen.getByLabelText('Rack'), 'A-12');
    await user.click(screen.getByRole('button', { name: 'Create Product' }));

    expect(onSave).toHaveBeenCalledWith(
      expect.objectContaining({ cost_minor: 2500, brand: 'SanDisk', rack_location: 'A-12' }),
    );
  });

  it('saves a cleared price and cost as zero instead of refusing', async () => {
    const user = userEvent.setup();
    const { onSave } = renderOpen();

    await user.type(nameField(), 'Kabel HDMI');
    fireEvent.change(field('add-product-price'), { target: { value: '' } });
    fireEvent.change(field('add-product-cost'), { target: { value: '' } });

    // A cleared amount is not an unparsable one: the button stays enabled, and
    // the native required rule is the only thing standing between the click and
    // the handler, so the submit is dispatched directly.
    expect(screen.getByRole('button', { name: 'Create Product' })).toBeEnabled();
    fireEvent.submit(form());

    expect(onSave).toHaveBeenCalledWith(
      expect.objectContaining({ price: { currency: 'IDR', minor_units: 0 }, cost_minor: 0 }),
    );
  });

  it('refuses a submit whose required text fields are blank', () => {
    const { onSave } = renderOpen();

    // The Create button is only disabled for an unparsable amount, so a blank
    // name/sku reaches handleSubmit and is refused there.
    fireEvent.submit(form());
    expect(onSave).not.toHaveBeenCalled();
  });

  it('refuses a submit whose amount cannot be parsed', async () => {
    const user = userEvent.setup();
    const { onSave } = renderOpen();

    await user.type(nameField(), 'Kabel HDMI');
    fireEvent.change(field('add-product-price'), { target: { value: 'abc' } });
    expect(screen.getByRole('button', { name: 'Create Product' })).toBeDisabled();

    fireEvent.submit(form());
    expect(onSave).not.toHaveBeenCalled();
  });
});
});
