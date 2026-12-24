/**
 * MONEY — the cash tender panel must speak the currency the tender field is
 * parsed in.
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

function tenderInput(): HTMLInputElement {
  return document.querySelector('.payment-tendered-input') as HTMLInputElement;
}

function quickButtons(): HTMLButtonElement[] {
  return Array.from(document.querySelectorAll<HTMLButtonElement>('.payment-quick-btn'));
}

describe('cash tender in the charge currency', () => {
  it("Exact writes the payable as the tender field's own decimal literal", async () => {
    await openCash();
    const exact = quickButtons().find((b) => b.classList.contains('payment-quick-btn--exact'));
    expect(exact, 'Exact button must render').not.toBeUndefined();
    fireEvent.click(exact!);
    // $10.00 at exponent 2. Before the fix this held "162500" — the base
    // minor-unit count, which the USD parser reads as $162,500.00.
    await waitFor(() => expect(tenderInput().value).toBe('10.00'));
  });

  it('offers quick-tender notes in the charge currency, not the base one', async () => {
    await openCash();
    const labels = quickButtons()
      .filter((b) => !b.classList.contains('payment-quick-btn--exact'))
      .map((b) => b.textContent ?? '');
    // The Rp notes the base currency would suggest (Rp 200.000, Rp 500.000 …)
    // are not notes a customer can hand over for a dollar charge.
    expect(labels.length).toBeGreaterThan(0);
    for (const label of labels) {
      expect(label, 'a quick-tender label must be a USD amount').toContain('$');
      expect(label).not.toContain('Rp');
    }
  });

  it('reports the change in the charge currency', async () => {
    await openCash();
    // $20.00 tendered against a $10.00 payable: change is $10.00. Parsed at the
    // charge currency, so the amount stays in the same unit the cashier reads.
    fireEvent.change(tenderInput(), { target: { value: '20.00' } });
    await waitFor(() => {
      const preview = document.querySelector('.payment-change-amount');
      expect(preview, 'change preview must render').not.toBeNull();
      // The formatter localises the separator and spacing ('$ 10,00' under the
      // test locale), which is presentation; the UNIT is the assertion.
      expect(preview!.textContent).toMatch(/\$\s?10[.,]00/);
    });
  });

  it('does not call a valid charge-currency tender unreadable', async () => {
    // Base IDR (exponent 0) / charge USD (exponent 2): "5.00" parses as 500
    // cents at USD but is REFUSED at IDR, which rejects fractional decimals.
    // The flag that drives the message ("Check the amount…" vs "Insufficient")
    // was computed at the base currency, so a perfectly readable dollar tender
    // was reported as unreadable — and "insufficient" was never shown.
    await openCash();
    fireEvent.change(tenderInput(), { target: { value: '5.00' } });
    await waitFor(() => {
      const preview = document.querySelector('.payment-change-amount');
      expect(preview, 'change preview must render').not.toBeNull();
      expect(preview!.textContent).toContain('Insufficient amount');
      expect(preview!.textContent).not.toContain('Check the amount');
    });
  });
});
