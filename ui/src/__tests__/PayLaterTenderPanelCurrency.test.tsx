/**
 * MONEY-26b — the kasbon panel must not invent a total it cannot compute.
 *
 * `PayLaterTenderPanel` printed `summary.outstandingTotal.minor_units +
 * currentTotal.minor_units` stamped with `currentTotal.currency`: across
 * currencies that adds unlike units and labels the sum with the cart's code
 * (an IDR 500,000 debt printed as part of a USD total). Its over-limit warning
 * read the same unusable number through `summary?.… ?? 0`, so while the summary
 * was loading — or after it FAILED — the customer's known debt counted as zero
 * and the warning vanished.
 *
 * Honest behaviour: state a total only when both halves are in one currency, and
 * say so when the balance could not be read.
 */
import { describe, expect, it } from 'vitest';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import PayLaterTenderPanel from '@/features/sales/payment/PayLaterTenderPanel';
import type { CustomerDto } from '@/api/customers';
import type { CustomerReceivablesSummary } from '@/api/receivables';
import type { Money } from '@/types/domain';

const idr = (minor: number): Money => ({ minor_units: minor, currency: 'IDR' });
const usd = (minor: number): Money => ({ minor_units: minor, currency: 'USD' });

const customer: CustomerDto = {
  id: 'cust-1',
  name: 'Pak Budi',
  email: 'budi@example.com',
  phone: '08123456789',
  notes: '',
  created_at: '2026-10-21T00:00:00Z',
  updated_at: '2026-10-21T00:00:00Z',
};

const idrSummary: CustomerReceivablesSummary = {
  customerId: 'cust-1',
  outstandingTotal: idr(500_000),
  openCount: 2,
  hasOverdue: false,
};
const usdSummary: CustomerReceivablesSummary = {
  customerId: 'cust-1',
  outstandingTotal: usd(3_000),
  openCount: 1,
  hasOverdue: false,
};

async function renderPanel(summary: CustomerReceivablesSummary | null, currentTotal: Money, loading = false, limit = 0) {
  await renderInAct(withFluent(
    <PayLaterTenderPanel
      customer={customer}
      onOpenCustomerSearch={() => {}}
      summary={summary}
      loadingSummary={loading}
      currentTotal={currentTotal}
      creditLimitMinor={limit}
    />,
    salesFtl,
  ));
}

describe('PayLaterTenderPanel money honesty', () => {
  it('states no projected total when the debt is in another currency', async () => {
    await renderPanel(usdSummary, idr(200_000));
    const text = document.querySelector('.payment-pay-later-section')?.textContent ?? '';
    // The old code printed USD 3,000 + IDR 200,000 as "IDR 203,000.00" style junk.
    expect(text).not.toMatch(/\$\s?3[.,]000[.,]?00\s*\+?/);
    const projected = document.querySelector('.payment-pay-later-stat-value--projected');
    expect(projected, 'no cross-currency projected total may be printed').toBeNull();
  });

  it('states the projected total when both are in one currency', async () => {
    await renderPanel(idrSummary, idr(200_000));
    const projected = document.querySelector('.payment-pay-later-stat-value--projected');
    expect(projected).not.toBeNull();
    expect(projected!.textContent).toContain('700');
  });

  it('says the balance could not be read rather than showing no debt at all', async () => {
    await renderPanel(null, idr(200_000), false);
    const text = document.querySelector('.payment-pay-later-section')?.textContent ?? '';
    expect(text).toMatch(/could not be (read|verified|loaded)/i);
  });

  it('warns only when a usable total is known to exceed the limit', async () => {
    await renderPanel(null, idr(9_000_000), false, 100_000);
    // The unknown-debt notice shares the warning styling on purpose; what must be
    // absent is the LIMIT verdict, which cannot be reached without a total.
    expect(
      document.querySelector('.payment-pay-later-warning:not([data-debt-unknown])'),
      'unknown debt must not fake a limit warning',
    ).toBeNull();
    expect(document.querySelector('[data-debt-unknown]')).not.toBeNull();
  });
});
