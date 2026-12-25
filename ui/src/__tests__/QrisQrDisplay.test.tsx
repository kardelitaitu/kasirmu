// ── QrisQrDisplay exit-animation tests ────────────────────────────
//
// Pins the contract for the entry+exit cohesion added in the
// sibling-surfaces polish. The × button triggers a layered
// (overlay + container) fade via mirror keyframes. The payment-
// confirmed flow intentionally SNAPS (it's a navigate-to-next-state
// transition where the parent unmounts QrisQrDisplay directly —
// adding a fade-out here would visually double-up per the skill's
// rule).
//
// Test consumer pattern: a real React component (HostModal) drives
// the modal's `isOpen` state, with a mutable `hostRef` so the test
// can peek at state synchronously WITHOUT calling React hooks
// outside a render context (which would throw "useState is null").

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { useState } from 'react';
import { act } from 'react';
import { render, fireEvent, screen } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import QrisQrDisplay from '@/components/QrisQrDisplay';
import { listen } from '@/api/tauri';

import {
  ExitAnimHost,
  createExitAnimHostRef,
  advanceFadeSync,
  expectExiting,
  expectNotExiting,
} from './test-utils/exitAnimHost';
import type { ExitAnimHostRef } from './test-utils/exitAnimHost';

// ── Mutable host-state ref (extends shared ExitAnimHostRef) ───────

interface HostRef extends ExitAnimHostRef {
  paid: boolean;
  setPaid: (v: boolean) => void;
}

function makeHostRef(): HostRef {
  return { ...createExitAnimHostRef(), paid: false, setPaid: () => {} };
}

function HostModal({
  initialOpen = true,
  hostRef,
  onPaymentConfirmed,
}: {
  initialOpen?: boolean;
  hostRef: HostRef;
  onPaymentConfirmed?: () => void;
}) {
  const [paid, setPaid] = useState(false);
  // Mirror extra state into the ref on every render so tests can read
  // it synchronously after fireEvent advances ticks.
  hostRef.paid = paid;
  hostRef.setPaid = setPaid;
  return (
    <ExitAnimHost hostRef={hostRef} initialOpen={initialOpen}>
      {(open, setOpen) => (
        <>
          <span data-testid="open-state">{String(open)}</span>
          <span data-testid="paid-state">{String(paid)}</span>
          <QrisQrDisplay
            amount={25000}
            currency="IDR"
            reference="REF-1234"
            isOpen={open}
            onClose={() => setOpen(false)}
            onPaymentConfirmed={() => {
              setPaid(true);
              onPaymentConfirmed?.();
            }}
          />
        </>
      )}
    </ExitAnimHost>
  );
}

describe('QrisQrDisplay exit-animation polish', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('does not render when isOpen=false', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} initialOpen={false} />, salesFtl));
    expect(document.querySelector('.qris-overlay')).toBeNull();
  });

  it('renders overlay + container with NO exit class when open', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    const overlay = document.querySelector('.qris-overlay');
    const container = document.querySelector('.qris-container');
    expect(overlay).toBeTruthy();
    expect(container).toBeTruthy();
    expectNotExiting(overlay, 'qris-overlay');
    expectNotExiting(container, 'qris-container');
  });

  it('× button applies BOTH --exiting classes (layered exit) then fades', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));

    fireEvent.click(document.querySelector('.qris-close') as HTMLElement);

    expectExiting(document.querySelector('.qris-overlay'), 'qris-overlay');
    expectExiting(document.querySelector('.qris-container'), 'qris-container');

    advanceFadeSync(299);
    expect(document.querySelector('.qris-overlay')).toBeTruthy();

    advanceFadeSync(1);
    expect(document.querySelector('.qris-overlay')).toBeNull();
    expect(hostRef.open).toBe(false);
    expect(screen.getByTestId('open-state').textContent).toBe('false');
  });

  it('disables the × button during the fade (no double-click race)', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    fireEvent.click(document.querySelector('.qris-close') as HTMLElement);

    const btn = document.querySelector<HTMLButtonElement>('.qris-close');
    expect(btn?.disabled).toBe(true);
  });

  it('× click mid-fade is idempotent (no double-timer)', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    fireEvent.click(document.querySelector('.qris-close') as HTMLElement);
    fireEvent.click(document.querySelector<HTMLButtonElement>('.qris-close')!);

    advanceFadeSync(300);
    expect(document.querySelector('.qris-overlay')).toBeNull();
  });

  it('payment-confirmed flow is allowed to snap (parent bypass)', () => {
    // The skill's "navigate to next state" pattern: parent flips
    // isOpen=false directly (no requestClose), so the surface just
    // unmounts. No fade expected.
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    expect(document.querySelector('.qris-overlay')).toBeTruthy();

    act(() => { hostRef.setOpen(false); });
    expect(document.querySelector('.qris-overlay')).toBeNull();
  });
});

describe('QrisQrDisplay — QR rendering & payment flow', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('renders the honest not-configured note — the 441-cell demo grid is retired', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    // The pre-R2 demo drew a 21×21 hash-seeded pseudo-QR that scanned
    // to nothing. With no merchant static payload the dialog must SAY
    // so, not pretend.
    expect(document.querySelectorAll('.qris-qr-cell').length).toBe(0);
    expect(document.querySelector('.qris-qr-grid')).toBeNull();
    expect(
      screen.getByText(/Merchant static QR not configured/i),
    ).toBeInTheDocument();
    // The cashier-assert path survives for the physical counter poster.
    expect(
      screen.getByRole('button', { name: 'I received the payment' }),
    ).toBeInTheDocument();
  });

  it('displays amount and reference correctly', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    // 25000 IDR minor = Rp 25.000 → exp-0 exponent renders 25000 IDR,
    // never the old hardcoded /100 '250.00 IDR'.
    expect(screen.getByText('25000 IDR')).toBeInTheDocument();
    expect(screen.getByText('REF-1234')).toBeInTheDocument();
    expect(screen.getByText('kasir.mu Store')).toBeInTheDocument();
    expect(screen.getByText('QRIS')).toBeInTheDocument();
    expect(screen.getByText('Scan with your payment app')).toBeInTheDocument();
  });

  it('shows spinner and waiting status initially', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    const status = document.querySelector('.qris-status');
    expect(status).toBeTruthy();
    expect(status).toHaveAttribute('role', 'status');
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(document.querySelector('.qris-spinner')).toBeInTheDocument();
    expect(document.querySelector('.qris-status--success')).toBeNull();
  });

  it('manual mode never confirms on its own — the cashier is the only oracle', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));

    // Initial: waiting, with the explicit assertion affordance.
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'I received the payment' }),
    ).toBeInTheDocument();

    // The retired demo auto-confirmed at 8 s (4 fake polls). No timer,
    // however long it runs, may now mint a confirmed payment.
    act(() => {
      vi.advanceTimersByTime(60_000);
    });
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(document.querySelector('.qris-status--success')).toBeNull();
  });

  it('the cashier assert confirms, and the parent is called after the 1200ms handoff', () => {
    const onPaymentConfirmed = vi.fn();
    const hostRef = makeHostRef();
    render(
      withFluent(
        <HostModal
          hostRef={hostRef}
          onPaymentConfirmed={onPaymentConfirmed}
        />,
        salesFtl,
      ),
    );

    fireEvent.click(
      screen.getByRole('button', { name: 'I received the payment' }),
    );

    // Confirmed state renders; the settle callback rides the delay.
    expect(screen.getByText('Payment confirmed!')).toBeInTheDocument();
    expect(document.querySelector('.qris-status--success')).toBeInTheDocument();
    expect(onPaymentConfirmed).not.toHaveBeenCalled();

    act(() => {
      vi.advanceTimersByTime(1199);
    });
    expect(onPaymentConfirmed).not.toHaveBeenCalled();

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
  });

  it('closing without the handoff resets: a re-opened dialog cannot inherit a stale confirmed state', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));

    // Assert, then close DURING the 1200ms handoff (parent never called).
    fireEvent.click(
      screen.getByRole('button', { name: 'I received the payment' }),
    );
    expect(screen.getByText('Payment confirmed!')).toBeInTheDocument();

    act(() => { hostRef.setOpen(false); });
    act(() => { vi.advanceTimersByTime(200); }); // Exit animation clears DOM
    expect(document.querySelector('.qris-overlay')).toBeNull();

    // Reopen: back to waiting with the assert available again — the
    // stale-confirmed hazard the old reset-on-close covered is pinned
    // here without the fake poller that used to force it.
    act(() => { hostRef.setOpen(true); });
    act(() => { vi.advanceTimersByTime(50); });
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'I received the payment' }),
    ).toBeInTheDocument();
  });
});

// ── QRIS Auto mode (agents-3): real QR, real poll, gateway countdown ─
describe('QrisQrDisplay — QRIS Auto mode', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  function renderAuto(
    overrides: Partial<{
      pollSettled: () => Promise<boolean>;
      expiresInSeconds: number;
      onExpired: () => void;
      onReissue: () => void;
      onClose: () => void;
      onPaymentConfirmed: () => void;
    }> = {},
  ) {
    // exactOptionalPropertyTypes: pass the auto props only when set —
    // `prop: undefined` is not the same as `prop` absent here.
    const autoProps = {
      qrString: '000201020126604508ID.CO.QRIS.WWW',
      ...(overrides.pollSettled !== undefined && { pollSettled: overrides.pollSettled }),
      ...(overrides.expiresInSeconds !== undefined && { expiresInSeconds: overrides.expiresInSeconds }),
      ...(overrides.onExpired !== undefined && { onExpired: overrides.onExpired }),
      ...(overrides.onReissue !== undefined && { onReissue: overrides.onReissue }),
    };
    return render(
      withFluent(
        <QrisQrDisplay
          amount={15000}
          currency="IDR"
          reference="ORDER-1"
          isOpen
          onClose={overrides.onClose ?? (() => {})}
          onPaymentConfirmed={overrides.onPaymentConfirmed ?? (() => {})}
          {...autoProps}
        />,
        salesFtl,
      ),
    );
  }

  it('renders a real scannable QR instead of the 441-cell placeholder', () => {
    renderAuto({ pollSettled: async () => false, expiresInSeconds: 300 });
    // The pseudo-grid is GONE in auto mode — a scanner cannot read it, and
    // rendering it alongside a real code invites scanning the wrong one.
    expect(document.querySelectorAll('.qris-qr-cell').length).toBe(0);
    expect(document.querySelector('.qris-qr-real svg')).toBeTruthy();
  });

  it('manual mode renders no countdown row', () => {
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));
    expect(document.querySelector('.qris-countdown')).toBeNull();
  });

  it('polls on the real schedule and confirms only when settled', async () => {
    let settled = false;
    const pollSettled = vi.fn(async () => settled);
    const onPaymentConfirmed = vi.fn();
    renderAuto({
      pollSettled,
      expiresInSeconds: 300,
      onPaymentConfirmed,
    });

    // First probe at t=2s.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(pollSettled).toHaveBeenCalledTimes(1);
    expect(screen.queryByText('Payment confirmed!')).toBeNull();

    // Payment lands; next scheduled probe (t=2+3=5s) observes it.
    settled = true;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3000);
    });
    expect(screen.getByText('Payment confirmed!')).toBeInTheDocument();

    // Same 1200ms confirmation beat the manual flow has (receipt tail
    // needs the modal focused before the parent starts finalizing).
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1199);
    });
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
  });

  it('counts down and expires; the poll loop stops at expiry', async () => {
    let polls = 0;
    const pollSettled = vi.fn(async () => {
      polls += 1;
      return false;
    });
    const onExpired = vi.fn();
    renderAuto({ pollSettled, expiresInSeconds: 5, onExpired });

    expect(document.querySelector('.qris-countdown')).toBeTruthy();
    expect(polls).toBe(0);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(onExpired).toHaveBeenCalledTimes(1);
    expect(screen.getByText('The QR code expired')).toBeInTheDocument();

    const pollsAtExpiry = polls;
    // An expired QR never settles; polling more just hammers the endpoint.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(20000);
    });
    expect(polls).toBe(pollsAtExpiry);
  });

  it('expired view offers re-issue and cancel', async () => {
    const onReissue = vi.fn();
    const onClose = vi.fn();
    renderAuto({
      pollSettled: async () => false,
      expiresInSeconds: 5,
      onReissue,
      onClose,
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });

    fireEvent.click(screen.getByText('Generate a new QR'));
    expect(onReissue).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByText('Cancel payment'));
    // Cancel goes through the exit animation, then the parent's onClose
    // (which voids the pending sale) — same layered close as the × button.
    expect(onClose).not.toHaveBeenCalled();
    advanceFadeSync(300);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('QrisQrDisplay — Zero-MDR QRIS Notification Listener', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
    delete window.__kasirmuNative;
  });

  it('automatically verifies payment when push notification event arrives with matching amount', () => {
    const onPaymentConfirmed = vi.fn();
    const hostRef = makeHostRef();
    render(
      withFluent(
        <HostModal
          hostRef={hostRef}
          onPaymentConfirmed={onPaymentConfirmed}
        />,
        salesFtl,
      ),
    );

    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();

    // Dispatch native payment notification from BCA for 25000 IDR (matches invoice)
    act(() => {
      window.dispatchEvent(
        new CustomEvent('kasirmu:qrisPaymentNotification', {
          detail: {
            provider: 'BCA',
            amountMinor: 25000,
            amountFormatted: 'Rp 25.000',
            rawText: 'Transfer Masuk Rp 25.000 dari BUDI SANTOSO',
            packageName: 'com.bca',
            timestamp: Date.now(),
          },
        }),
      );
    });

    // Payment detected and verified!
    expect(screen.getByText('Payment verified via BCA!')).toBeInTheDocument();
    expect(document.querySelector('.qris-status--success')).toBeInTheDocument();

    // Settle callback is triggered after 1200ms
    act(() => {
      vi.advanceTimersByTime(1200);
    });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
  });

  it('ignores push notifications with non-matching amount', () => {
    const onPaymentConfirmed = vi.fn();
    const hostRef = makeHostRef();
    render(
      withFluent(
        <HostModal
          hostRef={hostRef}
          onPaymentConfirmed={onPaymentConfirmed}
        />,
        salesFtl,
      ),
    );

    // Dispatch notification with 50000 IDR (invoice is 25000)
    act(() => {
      window.dispatchEvent(
        new CustomEvent('kasirmu:qrisPaymentNotification', {
          detail: {
            provider: 'Mandiri',
            amountMinor: 50000,
          },
        }),
      );
    });

    // Still waiting
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(document.querySelector('.qris-status--success')).toBeNull();
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
  });

  it('displays listening indicator when native listener is enabled', () => {
    window.__kasirmuNative = {
      isQrisNotificationListenerEnabled: () => true,
    };
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));

    expect(screen.getByText('Auto-verifying via bank push notifications...')).toBeInTheDocument();
    expect(document.querySelector('.qris-listener-pulse-dot')).toBeInTheDocument();
  });

  it('displays enable hint and invokes openNotificationListenerSettings when clicked', () => {
    const openSettings = vi.fn();
    window.__kasirmuNative = {
      isQrisNotificationListenerEnabled: () => false,
      openNotificationListenerSettings: openSettings,
    };
    const hostRef = makeHostRef();
    render(withFluent(<HostModal hostRef={hostRef} />, salesFtl));

    const enableBtn = screen.getByRole('button', { name: 'Enable instant auto-verification' });
    expect(enableBtn).toBeInTheDocument();

    fireEvent.click(enableBtn);
    expect(openSettings).toHaveBeenCalledTimes(1);
  });

  it('verifies payment when notification is received via Tauri event', () => {
    type ListenHandler = Parameters<typeof listen>[1];
    let tauriHandler: ListenHandler | undefined;
    vi.mocked(listen).mockImplementation((event, handler) => {
      if (event === 'kasirmu:qrisPaymentNotification') {
        tauriHandler = handler;
      }
      return Promise.resolve(() => {});
    });

    const onPaymentConfirmed = vi.fn();
    const hostRef = makeHostRef();
    render(
      withFluent(
        <HostModal
          hostRef={hostRef}
          onPaymentConfirmed={onPaymentConfirmed}
        />,
        salesFtl,
      ),
    );

    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(tauriHandler).toBeDefined();

    act(() => {
      tauriHandler?.({
        event: 'kasirmu:qrisPaymentNotification',
        id: 1,
        payload: {
          provider: 'Mandiri',
          amountMinor: 25000,
          amountFormatted: 'Rp 25.000',
          rawText: 'Transfer Masuk Rp 25.000 via Tauri',
          packageName: 'id.co.bankmandiri.mandirionline',
          timestampMs: Date.now(),
        },
      });
    });

    expect(screen.getByText('Payment verified via Mandiri!')).toBeInTheDocument();
    expect(document.querySelector('.qris-status--success')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1200);
    });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
  });

  // ── Confirm guards: amount alone must never confirm ─────────────
  // A stale or replayed notification for the same amount (previous
  // sale, re-delivered push) must not confirm a new sale. The event
  // carries a device timestamp (Kotlin `timestamp`, Rust
  // `timestampMs`); auto-confirm requires it fresh and in-window.
  const GUARD_NOW = new Date('2026-12-25T11:00:00+07:00').getTime();

  function dispatchNotification(detail: Record<string, unknown>) {
    act(() => {
      window.dispatchEvent(
        new CustomEvent('kasirmu:qrisPaymentNotification', { detail }),
      );
    });
  }

  it('ignores a matching notification timestamped before the dialog opened', () => {
    vi.setSystemTime(GUARD_NOW);
    const onPaymentConfirmed = vi.fn();
    render(
      withFluent(
        <HostModal hostRef={makeHostRef()} onPaymentConfirmed={onPaymentConfirmed} />,
        salesFtl,
      ),
    );
    dispatchNotification({
      provider: 'BCA',
      amountMinor: 25000,
      packageName: 'com.bca',
      rawText: 'stale-before-open',
      timestamp: GUARD_NOW - 60_000,
    });
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
  });

  it('ignores a matching notification from beyond the future-skew allowance', () => {
    vi.setSystemTime(GUARD_NOW);
    const onPaymentConfirmed = vi.fn();
    render(
      withFluent(
        <HostModal hostRef={makeHostRef()} onPaymentConfirmed={onPaymentConfirmed} />,
        salesFtl,
      ),
    );
    dispatchNotification({
      provider: 'BCA',
      amountMinor: 25000,
      packageName: 'com.bca',
      rawText: 'future-beyond-skew',
      timestampMs: GUARD_NOW + 121_000,
    });
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
  });

  it('ignores a matching notification with no timestamp (manual path remains)', () => {
    vi.setSystemTime(GUARD_NOW);
    const onPaymentConfirmed = vi.fn();
    render(
      withFluent(
        <HostModal hostRef={makeHostRef()} onPaymentConfirmed={onPaymentConfirmed} />,
        salesFtl,
      ),
    );
    dispatchNotification({
      provider: 'BCA',
      amountMinor: 25000,
      packageName: 'com.bca',
      rawText: 'no-timestamp',
    });
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
  });

  it('ignores a matching notification older than the max age at receipt', () => {
    vi.setSystemTime(GUARD_NOW);
    const onPaymentConfirmed = vi.fn();
    render(
      withFluent(
        <HostModal hostRef={makeHostRef()} onPaymentConfirmed={onPaymentConfirmed} />,
        salesFtl,
      ),
    );
    // Dialog stays open 6 minutes; a notification from 30s after open
    // is now 330s old — past the 300s QR-validity-aligned max age.
    act(() => {
      vi.advanceTimersByTime(360_000);
    });
    dispatchNotification({
      provider: 'BCA',
      amountMinor: 25000,
      packageName: 'com.bca',
      rawText: 'aged-past-max',
      timestamp: GUARD_NOW + 30_000,
    });
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    expect(onPaymentConfirmed).not.toHaveBeenCalled();
  });

  it('the same notification cannot confirm twice across remounts', () => {
    vi.setSystemTime(GUARD_NOW);
    const onPaymentConfirmed = vi.fn();
    const detail = {
      provider: 'BCA',
      amountMinor: 25000,
      packageName: 'com.bca',
      rawText: 'replay-across-remount',
      timestamp: GUARD_NOW + 1_000,
    };
    const first = render(
      withFluent(
        <HostModal hostRef={makeHostRef()} onPaymentConfirmed={onPaymentConfirmed} />,
        salesFtl,
      ),
    );
    dispatchNotification(detail);
    expect(screen.getByText('Payment verified via BCA!')).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(1200);
    });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
    first.unmount();

    // New sale, same amount, replayed notification: must not confirm.
    render(
      withFluent(
        <HostModal hostRef={makeHostRef()} onPaymentConfirmed={onPaymentConfirmed} />,
        salesFtl,
      ),
    );
    dispatchNotification(detail);
    expect(screen.getByText('Waiting for payment...')).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(1200);
    });
    expect(onPaymentConfirmed).toHaveBeenCalledTimes(1);
  });
});
