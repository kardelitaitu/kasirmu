/**
 * MONEY-27 — split-tender ROWS must speak the currency their amounts are parsed in.
 *
 * `useTenderMath` parses each split row at `cartCurrency` and computes
 * `splitTotals.remaining` in that unit, but the rows were rendered with
 * `currency={total.currency}` (the BASE currency): the chip read "IDR" beside a
 * dollar amount, and after one row the Remaining line printed a base-currency
 * figure that does not reconcile with the (charge-currency) sum the guard is
 * actually checking. That is a unit error in the one place a cashier checks their
 * arithmetic.
 *
 * `useTenderMath` parses the tender input at `cartCurrency` (the CHARGE
 * currency) and the converter is a fixed-point base→charge conversion. The
 * panel, however, was handed `total` — the BASE-currency Money — and built its
 * quick-tender buttons and its Exact string from that Money's exponent and
 * minor units. With a base IDR (exponent 0) cart charged in USD (exponent 2):
 *
 *   payable = IDR 162,500 @ 16,250  ->  USD 10.00 = 1000 minor
 *   Exact wrote "162500"  -> parsed at USD = 162500.00 minor = $162,500.00
 *   quick Rp 200,000      -> "200000" parsed at USD = 20,000,000 minor
 *
 * and `tenderedMinor` is what the completed sale stores (PaymentModal.tsx:1640),
 * so the cash collected was recorded 200,000x too large. The panel's copy of the
 * money is what has to change; the parser was already correct, which is why no
 * hook-level test could see this.
 *
 * The rate read is mocked at the hook boundary here: useMultiCurrency's own
 * rate plumbing has its own suite (`__tests__/hooks/useMultiCurrencyRate.test.ts`),
 * and what this file pins is the hand-off between the modal, the panel and the
 * parser.
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import salesFtl from '@/locales/sales.ftl?raw';
import PaymentModal from '@/features/sales/PaymentModal';
import type { Money } from '@/types/domain';

// 1 USD = 16,250 IDR. Integer-exact at the fixture sizes used here
// (162,500 base minor -> 1,000 charge minor).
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
    effectiveRateInfo: { rate_millionths: 16_250, rate: 16_250, inverted: false },
    convertToChargeCurrency: (minorUnits: number | bigint) =>
      Math.round(Number(minorUnits) / 162.5),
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

const baseTotal: Money = { minor_units: 162_500, currency: 'IDR' };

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

describe('split tender rows in the charge currency', () => {
  it('labels each row and the remaining line in the currency the rows are parsed in', async () => {
    await openCash();
    const toggle = document.getElementById('payment-split-toggle-cb') as HTMLInputElement | null;
    expect(toggle, 'split toggle must render').not.toBeNull();
    fireEvent.click(toggle!);
    await waitFor(() => {
      expect(document.querySelectorAll('.payment-split-row').length).toBeGreaterThanOrEqual(2);
    });

    const chips = Array.from(document.querySelectorAll('.payment-split-currency')).map(
      (el) => el.textContent,
    );
    expect(chips.length).toBeGreaterThan(0);
    for (const chip of chips) {
      expect(chip, 'a split row is parsed at the charge currency').toBe('USD');
    }

    const remaining = document.querySelector('.payment-split-remaining-amount');
    expect(remaining, 'the remaining line must render').not.toBeNull();
    // $10.00 payable, no row filled: the whole payable is remaining.
    expect(remaining!.textContent).toMatch(/\$\s?10[.,]00/);
  });
});
