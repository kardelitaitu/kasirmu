// ── The failure and settlement halves of the QRIS auto tender ─────────────────
//
// The sibling useAutoQr.test.ts pins the reissue re-entry guard. Everything else
// in the hook decides what happens to a PENDING sale when the gateway misbehaves
// — and a pending sale left behind is a phantom charge to reconcile later:
//   · a charge that never produced a QR must void the sale it just created;
//   · a void that itself fails must be reported, not swallowed;
//   · cancel must void before it reports success, and say so when the void fails;
//   · confirm must keep the PAID sale pending on a finalize fault (never void it),
//     and surface the classified error banner;
//   · poll must answer false without a call when there is nothing to poll.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { useAutoQr } from './useAutoQr';
import { qrisAutoChargeScoped, qrisAutoStatusScoped } from '@/api/qris-auto';
import { voidPendingSale, type CompleteSaleResult } from '@/api/sales';
import type * as SalesApi from '@/api/sales';
import type { requiredLocalized } from '@/components';

vi.mock('@/api/qris-auto', () => ({
  qrisAutoChargeScoped: vi.fn(),
  qrisAutoStatusScoped: vi.fn(),
}));

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<typeof SalesApi>();
  return { ...actual, voidPendingSale: vi.fn() };
});

const sale = { saleId: 'sale-1' } as unknown as CompleteSaleResult;
const charge = {
  orderId: 'ORDER-A1',
  qrString: 'DEVQRIS|ORDER-A1',
  status: 'qr_issued' as const,
  amountMinor: 700,
  currency: 'USD',
  saleId: 'sale-1',
  expiresInSecs: 300,
};

function params() {
  return {
    sessionToken: 'tok' as string | undefined,
    effectiveTotalInCartCurrency: 700,
    attemptIdRef: { current: 'attempt-1' as string | null },
    l10nRef: { current: { getString: (id: string) => id } as unknown as Parameters<typeof requiredLocalized>[0] },
    buildGatewaySale: vi.fn(async () => sale),
    settleGatewaySale: vi.fn(async () => {}),
    classifyError: vi.fn(() => ({ message: 'classified', retryable: false })),
    setProcessing: vi.fn(),
    setPaymentError: vi.fn(),
    addToast: vi.fn(),
  };
}

function toasts(p: ReturnType<typeof params>) {
  return (p.addToast as unknown as { mock: { calls: [{ message: string; type: string }][] } }).mock.calls.map(
    ([a]) => a,
  );
}

/** Mount and drive one successful start, so the handlers see a live auto-QR. */
async function mountWithQr(overrides: Partial<ReturnType<typeof params>> = {}) {
  const p = { ...params(), ...overrides };
  const hook = renderHook(() => useAutoQr(p));
  await act(async () => {
    await hook.result.current.handleDynamicQrPay();
  });
  expect(hook.result.current.autoQr).not.toBeNull();
  return { p, result: hook.result, rerender: hook.rerender };
}

/** Drop the session token AFTER a QR exists, then re-render so the hook re-reads it. */
async function dropToken(p: ReturnType<typeof params>, rerender: () => void) {
  p.sessionToken = undefined;
  await act(async () => {
    rerender();
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(qrisAutoChargeScoped).mockResolvedValue(charge);
  vi.mocked(voidPendingSale).mockResolvedValue(undefined);
  vi.mocked(qrisAutoStatusScoped).mockResolvedValue({ settled: false } as never);
});

describe('useAutoQr — start failures never leave a phantom pending sale', () => {
  it('voids the sale and reports when the gateway returns no QR payload', async () => {
    vi.mocked(qrisAutoChargeScoped).mockResolvedValue({ ...charge, qrString: '' });
    const p = params();
    const { result } = renderHook(() => useAutoQr(p));

    await act(async () => {
      await result.current.handleDynamicQrPay();
    });

    expect(result.current.autoQr).toBeNull();
    expect(voidPendingSale).toHaveBeenCalledWith('tok', 'sale-1');
    expect(toasts(p)[0]).toMatchObject({ message: 'payment-qris-auto-charge-failed', type: 'error' });
    expect(p.setProcessing).toHaveBeenLastCalledWith(false);
  });

  it('voids the sale when the charge itself rejects', async () => {
    vi.mocked(qrisAutoChargeScoped).mockRejectedValue(new Error('gateway down'));
    const p = params();
    const { result } = renderHook(() => useAutoQr(p));

    await act(async () => {
      await result.current.handleDynamicQrPay();
    });

    expect(voidPendingSale).toHaveBeenCalledWith('tok', 'sale-1');
    expect(toasts(p)[0]).toMatchObject({ message: 'payment-qris-auto-charge-failed', type: 'error' });
  });

  it('reports a void that fails on top of the charge failure', async () => {
    // Two things went wrong; the cashier must learn the pending sale could not
    // be cleaned up, or nobody will reconcile it.
    vi.mocked(qrisAutoChargeScoped).mockRejectedValue(new Error('gateway down'));
    vi.mocked(voidPendingSale).mockRejectedValue(new Error('store offline'));
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const p = params();
    const { result } = renderHook(() => useAutoQr(p));

    await act(async () => {
      await result.current.handleDynamicQrPay();
    });

    const messages = toasts(p).map((t) => t.message);
    expect(messages).toContain('payment-toast-void-failed');
    expect(messages).toContain('payment-qris-auto-charge-failed');
    expect(errorSpy).toHaveBeenCalled();
    errorSpy.mockRestore();
  });

  it('does not try to void when the sale was never created', async () => {
    const p = {
      ...params(),
      buildGatewaySale: vi.fn(async () => Promise.reject(new Error('sale build failed'))),
    };
    const { result } = renderHook(() => useAutoQr(p));

    await act(async () => {
      await result.current.handleDynamicQrPay();
    });

    expect(voidPendingSale).not.toHaveBeenCalled();
    expect(toasts(p)[0]).toMatchObject({ message: 'payment-qris-auto-charge-failed' });
  });
});

describe('useAutoQr — reissue and cancel edge cases', () => {
  it('reissue without a session token reports the missing auth', async () => {
    const { p, result, rerender } = await mountWithQr();
    vi.mocked(qrisAutoChargeScoped).mockClear();
    await dropToken(p, rerender);

    await act(async () => {
      await result.current.handleAutoReissue();
    });

    expect(qrisAutoChargeScoped).not.toHaveBeenCalled();
    expect(toasts(p)).toContainEqual(expect.objectContaining({ message: 'pos-toast-auth-required' }));
  });

  it('reissue with no QR on screen is a silent no-op', async () => {
    const p = params();
    const { result } = renderHook(() => useAutoQr(p));
    await act(async () => {
      await result.current.handleAutoReissue();
    });
    expect(qrisAutoChargeScoped).not.toHaveBeenCalled();
    expect(p.addToast).not.toHaveBeenCalled();
  });

  it('cancel without a token reports the missing auth and keeps the QR', async () => {
    const { p, result, rerender } = await mountWithQr();
    await dropToken(p, rerender);
    act(() => {
      void result.current.handleAutoCancel();
    });
    expect(voidPendingSale).not.toHaveBeenCalled();
    expect(toasts(p)).toContainEqual(expect.objectContaining({ message: 'pos-toast-auth-required' }));
  });

  it('cancel clears the QR and confesses only after the void succeeds', async () => {
    const { p, result } = await mountWithQr();

    await act(async () => {
      result.current.handleAutoCancel();
      await Promise.resolve();
    });

    expect(result.current.autoQr).toBeNull();
    expect(voidPendingSale).toHaveBeenCalledWith('tok', 'sale-1');
    expect(toasts(p)).toContainEqual(
      expect.objectContaining({ message: 'payment-qris-auto-cancelled', type: 'info' }),
    );
  });

  it('cancel reports the void failure instead of a clean cancellation', async () => {
    vi.mocked(voidPendingSale).mockRejectedValue(new Error('store offline'));
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    const { p, result } = await mountWithQr();

    await act(async () => {
      result.current.handleAutoCancel();
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(toasts(p)).toContainEqual(expect.objectContaining({ message: 'payment-toast-void-failed' }));
    errorSpy.mockRestore();
  });
});

describe('useAutoQr — settlement and polling', () => {
  it('confirm settles the sale and never voids a paid sale on a finalize fault', async () => {
    const settle = vi.fn(async () => Promise.reject(new Error('ledger offline')));
    const { p, result } = await mountWithQr({ settleGatewaySale: settle });

    await act(async () => {
      await result.current.handleAutoConfirmed();
    });

    expect(settle).toHaveBeenCalledWith(sale, false);
    expect(voidPendingSale).not.toHaveBeenCalled();
    expect(toasts(p)).toContainEqual(
      expect.objectContaining({ message: 'payment-qris-gateway-failed', type: 'error' }),
    );
    expect(p.setPaymentError).toHaveBeenCalledWith({ message: 'classified', retryable: false });
    expect(result.current.autoQr).toBeNull();
    expect(p.setProcessing).toHaveBeenLastCalledWith(false);
  });

  it('confirm without a QR does nothing', async () => {
    const p = params();
    const { result } = renderHook(() => useAutoQr(p));
    await act(async () => {
      await result.current.handleAutoConfirmed();
    });
    expect(p.settleGatewaySale).not.toHaveBeenCalled();
  });

  it('poll answers false without a call when there is no QR or no token', async () => {
    const idle = params();
    const idleHook = renderHook(() => useAutoQr(idle));
    await act(async () => {
      expect(await idleHook.result.current.handleAutoPoll()).toBe(false);
    });
    expect(qrisAutoStatusScoped).not.toHaveBeenCalled();

    const { p, result, rerender } = await mountWithQr();
    await dropToken(p, rerender);
    await act(async () => {
      expect(await result.current.handleAutoPoll()).toBe(false);
    });
    expect(qrisAutoStatusScoped).not.toHaveBeenCalled();
  });

  it('poll forwards the gateway settled flag', async () => {
    const { result } = await mountWithQr();
    vi.mocked(qrisAutoStatusScoped).mockResolvedValue({ settled: true } as never);
    await act(async () => {
      expect(await result.current.handleAutoPoll()).toBe(true);
    });
    expect(qrisAutoStatusScoped).toHaveBeenCalledWith('tok', 'ORDER-A1');
  });
});

describe('useAutoQr — a double-tapped Dynamic QR Pay creates one pending sale', () => {
  it('builds the gateway sale once when Pay is dispatched twice', async () => {
    // AUTOQR-DOUBLE-PENDING-SALE-01. `handleDynamicQrPay` had no latch: the panel's
    // disabled state is React state, so two dispatches inside one await both ran
    // `buildGatewaySale` — and that prop starts a NEW cart (`startSaleScoped` in
    // PaymentModal.tsx:984) before completing it, so each dispatch creates its own
    // pending sale. The QRIS charge is deduped (both calls carry the attempt id as
    // the idempotency key while autoIssueSeq is 0), so the customer pays once while a
    // SECOND pending sale is left orphaned: `voidPendingSale` can only reach the one
    // the hook kept, and the phantom is money to reconcile later.
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    const p = params();
    p.buildGatewaySale = vi.fn(() => held) as unknown as typeof p.buildGatewaySale;

    const hook = renderHook(() => useAutoQr(p));

    await act(async () => {
      void hook.result.current.handleDynamicQrPay();
      void hook.result.current.handleDynamicQrPay();
    });

    expect(
      (p.buildGatewaySale as unknown as { mock: { calls: unknown[] } }).mock.calls.length,
      'a second tap started a second pending sale for one checkout',
    ).toBe(1);

    release(sale);
  });
});
