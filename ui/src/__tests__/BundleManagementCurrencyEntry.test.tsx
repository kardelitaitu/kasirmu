/**
 * BundleManagementScreen — the money the bundle editor asks for.
 *
 * The list renders a bundle's price through `formatMoney` ("$ 12,50"), so the
 * number in the row is a human amount. The editor beside it asked for the
 * INTEGER MINOR UNITS behind that amount, under a label that named no currency
 * ("Price"), and refused anything with a decimal ("12.50" -> Number -> 12.5 ->
 * "must be a whole, non-negative number"). In a USD/EUR store the operator
 * therefore had to convert by hand, and typing the visible amount was either
 * rejected or — as "12" for $12.50 — saved as $0.12.
 *
 * These cases pin the editor to the same units the row shows: the field
 * prefills the formatted amount, accepts a typed human amount, and converts at
 * the boundary through `parseMoneyInput`, exactly as ui/src/types/domain.ts
 * documents for every money input.
 */
import type { ReactNode } from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import BundleManagementScreen from '@/features/products/BundleManagementScreen';
import { type BundleWithItems } from '@/api/bundles';
import bundlesFtl from '@/locales/bundles.ftl?raw';

const { mockListBundles, mockCreateBundle, mockUpdateBundle } = vi.hoisted(() => ({
  mockListBundles: vi.fn(),
  mockCreateBundle: vi.fn(),
  mockUpdateBundle: vi.fn(),
}));

vi.mock('@/api/bundles', () => ({
  listBundles: (token: string) => mockListBundles(token),
  createBundle: (_token: string, args: unknown) => mockCreateBundle(args),
  updateBundle: (_token: string, bundle: unknown) => mockUpdateBundle(bundle),
  deleteBundle: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-test', activeWorkspace: null, logout: vi.fn() }),
  WorkspaceProvider: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

// Pin the store currency instead of mounting CurrencyProvider: its own IPC read
// settles a few ticks AFTER the fallback prop, so a provider-based test renders
// "Price (IDR)" first and then "Price (USD)" -- one assertion passes and the next
// fails (the same race round 64 recorded).
vi.mock('@/contexts/CurrencyContext', async (importOriginal) => {
  const actual = (await importOriginal()) as Record<string, unknown>;
  return {
    ...actual,
    useOptionalCurrency: () => ({
      currency: 'USD',
      setCurrency: vi.fn(),
      refresh: vi.fn(),
      loading: false,
    }),
  };
});

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(bundlesFtl));
const l10n = new ReactLocalization([bundle]);

function renderScreen() {
  return render(
    <LocalizationProvider l10n={l10n}>
      <BundleManagementScreen />
    </LocalizationProvider>,
  );
}

/** A USD store's $12.50 gift box whose one item carries no price override. */
function usdBundle(): BundleWithItems {
  return {
    bundle: {
      id: 'b-usd',
      bundle_sku: 'GIFT-BOX',
      name: 'Gift Box',
      description: '',
      bundle_price_minor: 1250,
      currency: 'USD',
      active: true,
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    },
    items: [{ id: 'i-1', bundle_id: 'b-usd', sku: 'SKU-001', qty: 2, unit_price_minor: null }],
  };
}

async function openEditor() {
  mockListBundles.mockResolvedValue([usdBundle()]);
  renderScreen();
  await waitFor(() => expect(screen.getByText('Gift Box')).toBeDefined());
  await userEvent.click(screen.getAllByText('Edit')[0]!.closest('button')!);
  await waitFor(() => expect(screen.getByText('Update')).toBeDefined());
}

function priceInput() {
  return document.getElementById('bundle-field-price') as HTMLInputElement;
}

function itemPriceInput() {
  return document.querySelector('.bundle-mgmt-item-price') as HTMLInputElement;
}

describe('BundleManagementScreen — the editor asks for the amount, not its minor units', () => {
  beforeEach(() => {
    mockListBundles.mockResolvedValue([]);
    mockCreateBundle.mockReset();
    mockUpdateBundle.mockReset();
    mockUpdateBundle.mockResolvedValue(usdBundle());
    mockCreateBundle.mockResolvedValue(usdBundle());
  });

  it('prefills a $12.50 bundle as 12.50 under a label that names the currency', async () => {
    await openEditor();

    expect(
      priceInput().value,
      'the editor prefilled the minor-unit integer (1250) while the row above it reads $ 12,50',
    ).toBe('12.50');
    // Read the label through its control rather than a plain-text matcher: Fluent
    // isolates the interpolated variable in U+2068/U+2069, so the label reads
    // "Price (⁨USD⁩)" and a /Price (USD)/ regex would never match.
    const labelText = priceInput().closest('label')?.textContent ?? '';
    expect(
      labelText,
      'the price label names no currency, so the operator cannot tell 1250 from $12.50',
    ).toContain('Price (');
    expect(labelText).toContain('USD');
  });

  it('saves a typed 12.50 as 1250 minor units', async () => {
    await openEditor();
    await userEvent.clear(priceInput());
    await userEvent.type(priceInput(), '12.50');
    await userEvent.click(screen.getByText('Update').closest('button')!);

    await waitFor(() => expect(mockUpdateBundle).toHaveBeenCalled());
    const args = mockUpdateBundle.mock.calls[0]![0] as { bundle: { bundle_price_minor: number } };
    expect(
      args.bundle.bundle_price_minor,
      'typing the amount the row displays must save that amount, not be refused or truncated',
    ).toBe(1250);
  });

  it('saves a typed item override of 9.99 as 999 minor units', async () => {
    await openEditor();
    await userEvent.clear(itemPriceInput());
    await userEvent.type(itemPriceInput(), '9.99');
    await userEvent.click(screen.getByText('Update').closest('button')!);

    await waitFor(() => expect(mockUpdateBundle).toHaveBeenCalled());
    const args = mockUpdateBundle.mock.calls[0]![0] as { items: { unit_price_minor: number | null }[] };
    expect(args.items[0]!.unit_price_minor, 'the item override is money too').toBe(999);
  });

  it('keeps an empty price meaning "sum of items"', async () => {
    await openEditor();
    await userEvent.clear(priceInput());
    await userEvent.click(screen.getByText('Update').closest('button')!);

    await waitFor(() => expect(mockUpdateBundle).toHaveBeenCalled());
    const args = mockUpdateBundle.mock.calls[0]![0] as { bundle: { bundle_price_minor: number | null } };
    expect(args.bundle.bundle_price_minor).toBeNull();
  });
});
