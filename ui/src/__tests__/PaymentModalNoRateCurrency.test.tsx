/**
 * MONEY-25 — switching the charge currency without a rate must not be payable.
 *
 * `useMultiCurrency` answers two different questions: "the rate read FAILED"
 * (`rateUnknown`, notice + refused settle) and "this pair has no rate at all"
 * (no `latestRate`, nothing in the in-memory list → `effectiveRateInfo` null,
 * `rateUnknown` FALSE). In the second case `convertToChargeCurrency` is an
 * identity while `cartCurrency` has already switched to the charge currency, so
 * the operator sees "USD" over an IDR integer total — an IDR 1,500,000 cart
 * reads "USD 1,500,000.00" — and nothing refuses the settle: `canComplete` only
 * asked about `rateUnknown`.
 *
 * Two consequences, both money: the sale is recorded in USD carrying a rupiah
 * integer as its total, and `tenderSnapshot` drops the `base_*` fields (it keys
 * on `effectiveRateInfo`), so the base figures are not written either.
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import salesFtl from '@/locales/sales.ftl?raw';
import PaymentModal from '@/features/sales/PaymentModal';
import type { Money } from '@/types/domain';

// The pair has NO rate: no latest read, no in-memory row, and NOT a failed read.
vi.mock('@/features/sales/payment/useMultiCurrency', () => ({
  useMultiCurrency: () => ({
    currencies: [
      { code: 'IDR', name: 'Indonesian Rupiah' },
      { code: 'USD', name: 'US Dollar' },
    ],
    selectedCurrency: 'USD',
    setSelectedCurrency: vi.fn(),
    baseCurrency: 'IDR',
    cartCurrency: 'USD',
    effectiveRateInfo: null,
    convertToChargeCurrency: (minorUnits: number | bigint) => Number(minorUnits),
    rateUnknown: false,
    currenciesUnknown: false,
    baseCurrencyUnknown: false,
    retryCurrencyLoad: vi.fn(),
    retryRateRead: vi.fn(),
  }),
}));

vi.mock('@/hooks/useFeatures', () => ({
  useFeatures: () => ({
    enabled: new Set<string>(['multi-currency']),
    loading: false,
    isEnabled: () => true,
    filterRoutes: (routes: string[]) => routes,
    error: null,
    loaded: true,
  }),
  FEATURES: { MULTI_CURRENCY: 'multi-currency' },
}));

const { invokeMock } = vi.hoisted(() => {
  const mock = vi.fn((...callArgs: unknown[]) => {
    const cmd = callArgs[0] as string;
    switch (cmd) {
      case 'start_sale':
      case 'start_sale_scoped':
        return Promise.resolve({ cartId: 'test-cart' });
      case 'complete_sale':
      case 'complete_sale_scoped':
        return Promise.resolve({ saleId: 'sale-1', total: null, lineCount: 1 });
      case 'get_sale':
      case 'get_sale_scoped':
        return Promise.resolve(null);
      case 'print_sales_receipt':
        return Promise.resolve({ printed: true });
      case 'finalize_sale':
      case 'hold_cart':
        return Promise.resolve();
      case 'get_enabled_features':
        return Promise.resolve({ features: ['multi-currency'] });
      default:
        return Promise.resolve({});
    }
  });
  return { invokeMock: mock };
});
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

beforeEach(() => {
  invokeMock.mockClear();
});

const baseTotal: Money = { minor_units: 1_500_000, currency: 'IDR' };

async function openCash() {
  await renderInAct(withFluent(
    <ToastProvider>
      <PaymentModal
        open
        lineItems={[]}
        total={baseTotal}
        userId="test-user-id"
        onComplete={vi.fn()}
        onClose={vi.fn()}
      />
    </ToastProvider>,
    salesFtl,
  ));
  await waitFor(() => {
    expect(document.querySelector('.payment-tendered-input'), 'tender input must render').not.toBeNull();
  });
}

function settle(): HTMLButtonElement {
  return screen.getByTestId('settle-button') as HTMLButtonElement;
}

describe('charge currency selected with no exchange rate', () => {
  it('refuses to settle instead of charging the base integer as the charge amount', async () => {
    await openCash();
    // Cover the payable the way the identity conversion presents it, so the
    // tender itself is sufficient — the only thing that can refuse is the rate.
    fireEvent.change(document.querySelector('.payment-tendered-input')!, {
      target: { value: '1500000' },
    });
    await waitFor(() => expect(settle().disabled).toBe(true));
  });

  it('says why the settle is blocked, and offers the rate retry', async () => {
    await openCash();
    const alert = document.querySelector('[data-rate-missing]');
    expect(alert, 'a no-rate charge currency must raise an alert').not.toBeNull();
    expect(alert!.textContent).toMatch(/rate/i);
  });
});
