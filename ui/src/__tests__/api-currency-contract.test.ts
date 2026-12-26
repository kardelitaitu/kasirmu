/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...args),
}));

import {
  getCurrencyInfo,
  listCurrenciesScoped,
  getDefaultCurrency,
  getDefaultCurrencyScoped,
  setDefaultCurrencyScoped,
  getLatestExchangeRateScoped,
  listExchangeRatesScoped,
  listLatestExchangeRatesScoped,
  createExchangeRateScoped,
  deleteExchangeRateScoped,
} from '@/api/currency';

// tauri-specta rc.29 generated commands forward an optional InvokeOptions
// argument, so loggedInvoke now receives a trailing undefined options arg.
// Assert the exact call tuple strictly: toHaveBeenCalledWith would treat a
// trailing undefined as redundant, while toStrictEqual pins the arity.
const expectSingleInvoke = (expected: unknown[]) => {
  expect(mockInvoke.mock.calls).toStrictEqual([expected]);
};

describe('currency.ts API contract', () => {
  const TOKEN = 'tok_curr';

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('getCurrencyInfo calls correct command', async () => {
    mockInvoke.mockResolvedValue({ code: 'IDR', symbol: 'Rp', decimals: 0 });
    const result = await getCurrencyInfo('IDR');
    expectSingleInvoke(['currency_info', { code: 'IDR' }, undefined]);
    expect(result.code).toBe('IDR');
  });

  it('listCurrenciesScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listCurrenciesScoped(TOKEN);
    expectSingleInvoke(['list_currencies_scoped', {
      sessionToken: TOKEN,
    }, undefined]);
  });

  // get_default_currency is the pre-session bootstrap READ (CurrencyProvider
  // sits above AuthProvider/WorkspaceProvider and has no token). The WRITE has
  // no unscoped command: `set_default_currency` was retired on 2026-12-24
  // (CURRENCY-DOORS-WITHOUT-A-SESSION-01) and writes go through the scoped
  // variant, which requires SETTINGS_EDIT.
  it('getDefaultCurrency calls correct command (no args)', async () => {
    mockInvoke.mockResolvedValue('IDR');
    const result = await getDefaultCurrency();
    expectSingleInvoke(['get_default_currency', undefined, undefined]);
    expect(result).toBe('IDR');
  });

  it('listExchangeRatesScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listExchangeRatesScoped(TOKEN);
    expectSingleInvoke(['list_exchange_rates_scoped', {
      sessionToken: TOKEN,
    }, undefined]);
  });

  // CUR-11: bounded latest-per-pair listing (PaymentModal picker).
  it('listLatestExchangeRatesScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listLatestExchangeRatesScoped(TOKEN);
    expectSingleInvoke(['list_latest_exchange_rates_scoped', {
      sessionToken: TOKEN,
    }, undefined]);
  });

  it('createExchangeRateScoped calls correct command', async () => {
    const args = { from_currency: 'USD', to_currency: 'IDR', rate_millionths: 15700000000 };
    mockInvoke.mockResolvedValue({ id: 'er1', ...args });
    const result = await createExchangeRateScoped(TOKEN, args);
    expectSingleInvoke(['create_exchange_rate_scoped', {
      sessionToken: TOKEN,
      args,
    }, undefined]);
    expect(result.id).toBe('er1');
  });

  it('deleteExchangeRateScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await deleteExchangeRateScoped(TOKEN, 'er1');
    expectSingleInvoke(['delete_exchange_rate_scoped', {
      sessionToken: TOKEN,
      id: 'er1',
    }, undefined]);
  });

  // The scoped default-currency pair and the date-effective lookup (CUR-04)
  // were the last dark wrappers here. The lookup is the one that matters at
  // checkout: it selects a rate by effective date instead of by list order, so
  // a dropped effectiveDate would silently apply a future rate.
  it('reads and writes the scoped default currency', async () => {
    mockInvoke.mockResolvedValue('IDR');
    await expect(getDefaultCurrencyScoped(TOKEN)).resolves.toBe('IDR');
    expectSingleInvoke(['get_default_currency_scoped', { sessionToken: TOKEN }, undefined]);

    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue(null);
    const args = { currency: 'USD' } as unknown as Parameters<typeof setDefaultCurrencyScoped>[1];
    await expect(setDefaultCurrencyScoped(TOKEN, args)).resolves.toBeUndefined();
    expectSingleInvoke([
      'set_default_currency_scoped',
      { sessionToken: TOKEN, args },
      undefined,
    ]);
  });

  it('passes the effective date through, and null when none is given', async () => {
    const rate = { from_currency: 'USD', to_currency: 'IDR', rate_millionths: 16_000_000 };
    mockInvoke.mockResolvedValue(rate);
    await expect(
      getLatestExchangeRateScoped(TOKEN, {
        fromCurrency: 'USD',
        toCurrency: 'IDR',
        effectiveDate: '2026-12-27',
      }),
    ).resolves.toBe(rate);
    expectSingleInvoke([
      'get_latest_exchange_rate_scoped',
      {
        sessionToken: TOKEN,
        fromCurrency: 'USD',
        toCurrency: 'IDR',
        effectiveDate: '2026-12-27',
      },
      undefined,
    ]);

    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue(null);
    await expect(
      getLatestExchangeRateScoped(TOKEN, { fromCurrency: 'USD', toCurrency: 'IDR' }),
    ).resolves.toBeNull();
    expectSingleInvoke([
      'get_latest_exchange_rate_scoped',
      { sessionToken: TOKEN, fromCurrency: 'USD', toCurrency: 'IDR', effectiveDate: null },
      undefined,
    ]);
  });
});
