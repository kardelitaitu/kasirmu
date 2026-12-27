import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act } from 'react';
import { render, screen } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import QrisQrDisplay from '@/components/QrisQrDisplay';

// ── QrisQrDisplay, the zero-MDR push-confirmation path (round 124) ──────────
//
// The characterization suite pins the manual display, and the auto-mode suite
// pins the poll schedule; neither ever DELIVERED a bank push notification, so
// the whole guard ladder above setStatus('confirmed') was dark:
//   :143 the native listener getter throwing (unknown, not off),
//   :170 an amount that belongs to another sale,
//   :191/:194-195 the fingerprint cap and the confirmation itself,
//   :253 a transient settlement-poll rejection that must keep polling.
//
// Every payload below carries its OWN timestamp, because the dedupe set is
// module-level and a repeated fingerprint would be dropped for the wrong reason.

vi.mock('@/api/tauri', () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

const AMOUNT = 25000;
const REFERENCE = 'qris-ref-124';

function renderDisplay(over: Record<string, unknown> = {}) {
  const onPaymentConfirmed = vi.fn();
  const onClose = vi.fn();
  const view = render(withFluent(
    <QrisQrDisplay
      amount={AMOUNT}
      currency="IDR"
      reference={REFERENCE}
      isOpen
      onClose={onClose}
      onPaymentConfirmed={onPaymentConfirmed}
      {...over}
    />,
    salesFtl,
  ));
  return { view, onPaymentConfirmed, onClose };
}

function push(detail: Record<string, unknown>) {
  act(() => {
    window.dispatchEvent(new CustomEvent('kasirmu:qrisPaymentNotification', { detail }));
  });
}

const freshStamp = () => Date.now();

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
});

afterEach(() => {
  vi.useRealTimers();
  delete (window as unknown as Record<string, unknown>)['__kasirmuNative'];
});

describe('QrisQrDisplay — push confirmation guards', () => {
  it('treats a throwing native listener getter as unknown, not off', () => {
    (window as unknown as Record<string, unknown>)['__kasirmuNative'] = {
      isQrisNotificationListenerEnabled: () => {
        throw new Error('bridge refused');
      },
    };
    const { view } = renderDisplay();
    expect(document.querySelector('.qris-overlay')).not.toBeNull();
    expect(screen.queryByText(/notification access/i)).toBeNull();
    view.unmount();
  });

  it('ignores an amount that belongs to another sale', () => {
    const { view, onPaymentConfirmed } = renderDisplay();
    push({ amount: AMOUNT + 500, timestampMs: freshStamp(), provider: 'GoPay' });
    act(() => { vi.advanceTimersByTime(1500); });
    expect(document.querySelector('.qris-status--success')).toBeNull();
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
    view.unmount();
  });

  it('ignores a notification stamped before the dialog opened', () => {
    const { view, onPaymentConfirmed } = renderDisplay();
    push({ amount: AMOUNT, timestampMs: Date.now() - 60_000, provider: 'OVO' });
    act(() => { vi.advanceTimersByTime(1500); });
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
    view.unmount();
  });

  it('confirms on a fresh matching push and hands the sale back once', () => {
    const { view, onPaymentConfirmed } = renderDisplay();
    const stamp = freshStamp();
    push({ amountMinor: AMOUNT, timestampMs: stamp, provider: 'DANA' });
    expect(document.querySelector('.qris-status--success')).not.toBeNull();
    act(() => { vi.advanceTimersByTime(1200); });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
    // A re-delivered push for the same sale must not confirm twice.
    push({ amountMinor: AMOUNT, timestampMs: stamp, provider: 'DANA' });
    act(() => { vi.advanceTimersByTime(1200); });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
    view.unmount();
  });

  it('drops a replayed fingerprint that already confirmed an earlier sale', () => {
    const stamp = freshStamp();
    const first = renderDisplay();
    push({ amountMinor: AMOUNT, timestampMs: stamp, provider: 'ShopeePay' });
    expect(document.querySelector('.qris-status--success')).not.toBeNull();
    first.view.unmount();
    // Same payload, NEW dialog: the local 'confirmed' flag is gone, so the
    // module-level fingerprint set is the only thing standing in the way.
    const second = renderDisplay();
    const before = second.onPaymentConfirmed.mock.calls.length;
    push({ amountMinor: AMOUNT, timestampMs: stamp, provider: 'ShopeePay' });
    act(() => { vi.advanceTimersByTime(1500); });
    expect(second.onPaymentConfirmed).toHaveBeenCalledTimes(before);
    second.view.unmount();
  });

  it('keeps polling through a transient settlement rejection', async () => {
    const pollSettled = vi.fn()
      .mockRejectedValueOnce(new Error('webhook lag'))
      .mockResolvedValueOnce(true);
    const onPaymentConfirmed = vi.fn();
    const view = render(withFluent(
      <QrisQrDisplay
        amount={AMOUNT}
        currency="IDR"
        reference={REFERENCE + '-auto'}
        isOpen
        onClose={vi.fn()}
        onPaymentConfirmed={onPaymentConfirmed}
        qrString="00020101021226"
        pollSettled={pollSettled}
        expiresInSeconds={300}
      />,
      salesFtl,
    ));
    await act(async () => { await vi.advanceTimersByTimeAsync(2_000); });
    expect(pollSettled).toHaveBeenCalledTimes(1);
    await act(async () => { await vi.advanceTimersByTimeAsync(3_000); });
    expect(pollSettled).toHaveBeenCalledTimes(2);
    act(() => { vi.advanceTimersByTime(1_300); });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
    view.unmount();
  });
});
