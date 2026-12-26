import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { useCustomerDisplay } from '@/features/sales/useCustomerDisplay';
import type { Money } from '@/types/domain';

/**
 * CUSTOMER-DISPLAY-RACE-01 — the first cart change can be lost.
 *
 * The show effect reads `displayIdRef.current` and depends only on
 * `[lines, total, sessionToken]`. Detection is a SEPARATE async effect keyed on
 * `[sessionToken]`. So any cart state that exists before detection resolves — the
 * draft restored on mount, or an item rung up while the hardware list is still in
 * flight — ran the show effect while the ref was null, and the detection re-render
 * does not change any of those deps. The display stays blank until the NEXT line
 * change. Measured pre-fix: zero displayShowScoped calls.
 */

const hw = vi.hoisted(() => ({
  list: vi.fn((..._args: unknown[]) => Promise.resolve([] as string[])),
  show: vi.fn((..._args: unknown[]) => Promise.resolve()),
  clear: vi.fn((..._args: unknown[]) => Promise.resolve()),
}));

vi.mock('@/api/hardware', () => ({
  listDisplaysScoped: (...args: unknown[]) => hw.list(...args),
  displayShowScoped: (...args: unknown[]) => hw.show(...args),
  displayClearScoped: (...args: unknown[]) => hw.clear(...args),
}));

type Props = { lines: { qty: number }[]; total: Money | null };

const noLines: { qty: number }[] = [];
const twoItems: { qty: number }[] = [{ qty: 2 }];
const ten: Money = { minor_units: 1000, currency: 'USD' };

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

beforeEach(() => {
  hw.list.mockReset();
  hw.show.mockClear();
  hw.clear.mockClear();
});

describe('useCustomerDisplay — detection resolving after the cart already has content', () => {
  it('pushes the cart that was rung up before the display was detected', async () => {
    const detected = deferred<string[]>();
    hw.list.mockReturnValue(detected.promise);

    const { rerender } = renderHook(
      (props: Props) => useCustomerDisplay({ sessionToken: 'sess', ...props }),
      { initialProps: { lines: noLines, total: null } as Props },
    );

    // The cashier rings something up while the hardware list is still in flight.
    rerender({ lines: twoItems, total: ten });
    expect(hw.show).not.toHaveBeenCalled();

    await act(async () => {
      detected.resolve(['pole-1']);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(hw.show).toHaveBeenCalledTimes(1);
    const [token, payload] = hw.show.mock.calls[0] as unknown as [
      string,
      // Wire keys are snake_case: DisplayShowArgs has no serde rename in
      // kasirmu-bridge::hardware, and the generated type says display_id. A camelCase
      // expectation here would pin the exact key the backend silently drops.
      { display_id: string; line1: string; line2: string },
    ];
    expect(token).toBe('sess');
    expect(payload.display_id).toBe('pole-1');
    expect(payload.line2.trim()).toBe('2 items');
  });

  it('clears a stale figure when detection arrives for an empty cart', async () => {
    const detected = deferred<string[]>();
    hw.list.mockReturnValue(detected.promise);

    renderHook(() => useCustomerDisplay({ sessionToken: 'sess', lines: noLines, total: null }));

    await act(async () => {
      detected.resolve(['pole-1']);
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(hw.clear).toHaveBeenCalledTimes(1);
    expect(hw.clear.mock.calls[0]).toEqual(['sess', 'pole-1']);
  });
});
