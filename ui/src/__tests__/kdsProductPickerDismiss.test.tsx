// ── KdsProductPickerModal — dismiss lifecycle and picked-row controls ──
//
// The contract suite (KdsProductPickerModal.test.tsx) pins add → confirm,
// backdrop/Escape cancel and the failed-fetch Retry, always with isOpen
// hard-coded true. Its own-suite coverage was 95/118 statements, and the dark
// set was every path that needs a MOUNTED component with isOpen changing:
// the exit fade (schedule, stale-timer clear, reopen cancel, unmount clear,
// the retired return null), plus the picked row's remove button, the
// quantity decrement and the search clear control.

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { useEffect, useState } from 'react';
import { KdsProductPickerModal } from '@/features/kds/components/KdsProductPickerModal';
import type { ProductDto } from '@/api/products';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const { mockListProductsScoped } = vi.hoisted(() => ({
  mockListProductsScoped: vi.fn(),
}));

vi.mock('@/api/products', () => ({
  listProductsScoped: (token: string) => mockListProductsScoped(token),
}));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(kdsFtl));
bundle.addResource(new FluentResource(sharedFtl));
const l10n = new ReactLocalization([bundle]);

function makeProduct(over: Partial<ProductDto> = {}): ProductDto {
  return {
    sku: 'ESPR',
    name: 'Espresso Shot',
    category: 'Hot Drinks',
    price: { minor_units: 15000, currency: 'IDR' },
    barcode: '8990000000001',
    in_stock: true,
    stock_qty: 10,
    tax_rate_ids: [],
    created_at: '',
    price_updated_at: '',
    product_type: 'restaurant',
    ...over,
  };
}

const ESPRESSO = makeProduct();
const CROISSANT = makeProduct({ sku: 'CROISS', name: 'Butter Croissant', category: 'Main Course' });

let setOpenRef: ((open: boolean) => void) | null = null;

function Harness(props: { pending?: boolean; onClose?: () => void; onConfirm?: () => void }) {
  const [open, setOpen] = useState(true);
  // Publishing a setter during render is the side effect the react-hooks rules
  // forbid; an effect on mount is the sanctioned place.
  useEffect(() => {
    setOpenRef = setOpen;
  }, []);
  return (
    <LocalizationProvider l10n={l10n}>
      <KdsProductPickerModal
        orderId="kds-order-1"
        sessionToken="tok-1"
        isOpen={open}
        pending={props.pending ?? false}
        onConfirm={props.onConfirm ?? vi.fn()}
        onClose={props.onClose ?? vi.fn()}
      />
    </LocalizationProvider>
  );
}

async function mount(props: { pending?: boolean; onClose?: () => void } = {}) {
  const view = render(<Harness {...props} />);
  await screen.findByTestId('kds-picker-search');
  return view;
}

beforeEach(() => {
  setOpenRef = null;
  mockListProductsScoped.mockReset();
  mockListProductsScoped.mockResolvedValue([ESPRESSO, CROISSANT]);
});

afterEach(() => {
  vi.useRealTimers();
});

describe('KdsProductPickerModal — search and the picked row', () => {
  it('filters as you type and the empty state offers a clear control', async () => {
    await mount();
    const search = screen.getByTestId('kds-picker-search');
    fireEvent.change(search, { target: { value: 'zzz' } });
    expect(screen.queryByText('Espresso Shot')).toBeNull();
    fireEvent.click(screen.getByTestId('kds-picker-clear-search'));
    expect(screen.getByText('Espresso Shot')).toBeTruthy();
    expect(screen.queryByTestId('kds-picker-clear-search')).toBeNull();
  });

  it('steps the picked quantity down and refuses to go below one', async () => {
    await mount();
    fireEvent.click(screen.getByTestId('kds-picker-product-ESPR'));
    fireEvent.click(screen.getByTestId('kds-picker-product-ESPR'));
    const inc = screen.getByTestId('kds-picker-qty-inc-ESPR');
    void inc;
    const value = () => screen.getByTestId('kds-picker-qty-dec-ESPR').parentElement!.textContent;
    expect(value()).toContain('2');
    fireEvent.click(screen.getByTestId('kds-picker-qty-dec-ESPR'));
    expect(value()).toContain('1');
    expect((screen.getByTestId('kds-picker-qty-dec-ESPR') as HTMLButtonElement).disabled).toBe(true);
  });

  it('removes a picked row from the basket', async () => {
    await mount();
    fireEvent.click(screen.getByTestId('kds-picker-product-ESPR'));
    expect(screen.getByTestId('kds-picker-remove-ESPR')).toBeTruthy();
    fireEvent.click(screen.getByTestId('kds-picker-remove-ESPR'));
    expect(screen.queryByTestId('kds-picker-remove-ESPR')).toBeNull();
    expect((screen.getByTestId('kds-picker-confirm') as HTMLButtonElement).disabled).toBe(true);
  });
});

describe('KdsProductPickerModal — mounted closed', () => {
  it('renders nothing and reads nothing while the parent keeps it closed', () => {
    // Production always renders this modal (KdsScreen.tsx:652) with
    // isOpen={pickerOrderId !== null}, so the closed-to-closed effect run is a
    // real state, not a test artefact.
    render(
      <LocalizationProvider l10n={l10n}>
        <KdsProductPickerModal
          orderId=""
          sessionToken="tok-1"
          isOpen={false}
          pending={false}
          onConfirm={vi.fn()}
          onClose={vi.fn()}
        />
      </LocalizationProvider>,
    );
    expect(screen.queryByTestId('kds-picker-search')).toBeNull();
    expect(mockListProductsScoped).not.toHaveBeenCalled();
  });
});

describe('KdsProductPickerModal — the dismiss lifecycle', () => {
  it('fades once and then retires the surface', async () => {
    const onClose = vi.fn();
    const { container } = await mount({ onClose });
    // The header close control is the path that TELLS the parent; the parent
    // owns isOpen, so the fade alone does not call onClose.
    fireEvent.click(screen.getByTestId('kds-picker-close'));
    expect(onClose).toHaveBeenCalledTimes(1);
    act(() => setOpenRef!(false));
    const overlay = container.querySelector('.kds-picker-overlay')!;
    expect(overlay.className).toContain('kds-picker-overlay--exiting');
    // Still mounted during the fade, gone once it elapses.
    expect(screen.getByTestId('kds-picker-search')).toBeTruthy();
    await act(async () => { await new Promise((r) => setTimeout(r, 350)); });
    expect(screen.queryByTestId('kds-picker-search')).toBeNull();
  });

  it('cancels the fade when it is reopened mid-flight', async () => {
    await mount();
    act(() => setOpenRef!(false));
    act(() => setOpenRef!(true));
    await act(async () => { await new Promise((r) => setTimeout(r, 350)); });
    // The reopen dropped --exiting and the pending timer never retired it.
    const overlay = document.querySelector('.kds-picker-overlay')!;
    expect(overlay.className).not.toContain('--exiting');
    expect(screen.getByTestId('kds-picker-search')).toBeTruthy();
  });

  it('clears its exit timer when it unmounts mid-fade', async () => {
    const clearSpy = vi.spyOn(globalThis, 'clearTimeout');
    const { unmount } = await mount();
    act(() => setOpenRef!(false));
    clearSpy.mockClear();
    unmount();
    // Unmount cleanup must cancel the pending retire timer explicitly.
    expect(clearSpy).toHaveBeenCalled();
    clearSpy.mockRestore();
    expect(screen.queryByTestId('kds-picker-search')).toBeNull();
  });
});
