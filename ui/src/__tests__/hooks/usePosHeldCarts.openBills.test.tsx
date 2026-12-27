//! Coverage for the Open Bills LIST plumbing in `usePosHeldCarts` — the
//! three arms the lease-conflict suite never reaches because it never turns
//! the restaurant-pos gate on: the generic-failure toast (:177 in the hook),
//! and the two tab-sync doors that re-read the shelf, the Tauri
//! `tabs:changed` listener (:187) and the DOM `kasirmu:tabs:changed` event
//! (:196).
//!
//! The hook refuses to load at all unless the workspace scope is
//! `restaurant-pos` (a single choke point added for the field
//! `permissionDenied`), and the global test-setup scope is `'default'`, so
//! every case here flips the scope explicitly.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, act, waitFor } from '@testing-library/react';
import {
  usePosHeldCarts,
  type UsePosHeldCartsParams,
} from '@/features/sales/hooks/usePosHeldCarts';
import { useWorkspaceScope } from '@/contexts/WorkspaceContext';
import { listOpenBillsScoped } from '@/api/sales';

// The Tauri listen shim: capture each subscription so a case can fire the
// payload the way the backend would.
const tauriHandlers = vi.hoisted(() => new Map<string, () => void>());

vi.mock('@/api/tauri', () => ({
  listen: vi.fn((event: string, handler: () => void) => {
    tauriHandlers.set(event, handler);
    return Promise.resolve(() => {});
  }),
}));

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    listOpenBillsScoped: vi.fn(() => Promise.resolve([])),
  };
});

const addToast = vi.fn();
const noop = vi.fn();

const l10nRef = {
  current: { getString: (id: string) => '«' + id + '»' },
} as unknown as UsePosHeldCartsParams['l10nRef'];

function params(overrides: Partial<UsePosHeldCartsParams> = {}): UsePosHeldCartsParams {
  return {
    sessionToken: 'tok',
    addToast: addToast as unknown as UsePosHeldCartsParams['addToast'],
    l10nRef,
    activeShift: { id: 'sh-1' } as never,
    lines: [],
    subtotal: null,
    discountPercent: 0,
    discountLabel: '',
    setLines: noop as never,
    setDiscount: noop as never,
    setTableNumber: noop as never,
    setCustomerName: noop as never,
    setGuestCount: noop as never,
    setTipPercent: noop as never,
    setServiceCharge: noop as never,
    setOrderType: noop as never,
    resetCart: noop as never,
    setAppliedPromotions: noop as never,
    onDispatchKitchen: noop as never,
    ...overrides,
  };
}

const listMock = vi.mocked(listOpenBillsScoped);

describe('usePosHeldCarts — the open-bills shelf plumbing', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tauriHandlers.clear();
    listMock.mockResolvedValue([]);
    vi.mocked(useWorkspaceScope).mockReturnValue({
      storeId: 'store-1',
      instanceId: 'instance-1',
      typeKey: 'restaurant-pos',
    } as never);
  });

  it('reports a refused shelf read with the localized toast, not the raw error', async () => {
    // A plain failure (no `permissionDenied` / `invalidSession` kind) is the
    // only actionable case: the silent kinds are swallowed on purpose.
    listMock.mockRejectedValue(new Error('database is locked'));

    renderHook(() => usePosHeldCarts(params()));

    await waitFor(() => expect(addToast).toHaveBeenCalled());
    const call = addToast.mock.calls[0]![0] as { message: string; type: string };
    expect(call.message).toContain('pos-toast-open-bills-failed');
    expect(call.message).not.toContain('database is locked');
    expect(call.type).toBe('error');
  });

  it('re-reads the shelf from both tab-sync doors', async () => {
    renderHook(() => usePosHeldCarts(params()));
    await waitFor(() => expect(listMock).toHaveBeenCalledTimes(1));

    // 1. the DOM event the same-window tabs broadcast
    await act(async () => {
      window.dispatchEvent(new Event('kasirmu:tabs:changed'));
    });
    await waitFor(() => expect(listMock).toHaveBeenCalledTimes(2));

    // 2. the Tauri event another window/tab raises
    const handler = tauriHandlers.get('tabs:changed');
    expect(handler, 'the hook must subscribe to tabs:changed').toBeTypeOf('function');
    await act(async () => {
      handler!();
    });
    await waitFor(() => expect(listMock).toHaveBeenCalledTimes(3));
  });
});
