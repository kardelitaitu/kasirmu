import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { useWorkspace } from '@/contexts/WorkspaceContext';

// Capture the Tauri event listeners the hook registers so a test can deliver
// the payloads the Rust LAN bridge emits (`tables:lock-acquired` /
// `tables:lock-released`, snake_case wire shape).
const tauriListeners = new Map<string, (event: { payload: unknown }) => void>();
const tauriEvents: Array<{ event: string; payload: unknown }> = [];
// Lease commands now route through `ui/src/api/tables.ts` (`loggedInvoke`), so
// capture the wrapper calls rather than the raw mocked tauri `invoke`.
const claimTableLeaseScoped = vi.hoisted(() => {
  const calls: Array<{ cmd: string; payload: unknown }> = [];
  const fn = vi.fn((sessionToken: string, tabId: string, tableNumber: string | null) => {
    calls.push({ cmd: 'claim_table_lease_scoped', payload: { sessionToken, tabId, tableNumber } });
    return Promise.resolve();
  });
  return Object.assign(fn, { calls });
});
const releaseTableLeaseScoped = vi.hoisted(() => {
  const calls: Array<{ cmd: string; payload: unknown }> = [];
  const fn = vi.fn((sessionToken: string, tabId: string) => {
    calls.push({ cmd: 'release_table_lease_scoped', payload: { sessionToken, tabId } });
    return Promise.resolve();
  });
  return Object.assign(fn, { calls });
});

vi.mock('@/api/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/api/tauri')>();
  return {
    ...actual,
    invoke: vi.fn(() => Promise.resolve(null)),
    listen: vi.fn((eventName: string, handler: (event: { payload: unknown }) => void) => {
      tauriListeners.set(eventName, handler);
      return Promise.resolve(() => {
        tauriListeners.delete(eventName);
      });
    }),
    emit: vi.fn((eventName: string, payload?: unknown) => {
      tauriEvents.push({ event: eventName, payload });
      return Promise.resolve();
    }),
    isTauriWebview: vi.fn(() => true),
  };
});

vi.mock('@/api/tables', () => ({
  claimTableLeaseScoped,
  releaseTableLeaseScoped,
}));

import {
  useTabLeases,
  resetMemoryLeasesForTest,
  TAB_LEASE_DURATION_MS,
} from '@/features/sales/hooks/useTabLeases';

function renderWithWorkspace() {
  // The app's test setup mocks `useWorkspace` with a fixed session token
  // (`mock-session-token`); assert against whatever that mock exposes rather
  // than a hard-coded literal.
  return renderHook(() => {
    const token = useWorkspace()?.sessionToken;
    const leases = useTabLeases();
    return { ...leases, sessionToken: token ?? '' };
  });
}

describe('useTabLeases hook', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    resetMemoryLeasesForTest();
    tauriListeners.clear();
    tauriEvents.length = 0;
    claimTableLeaseScoped.mockClear();
    releaseTableLeaseScoped.mockClear();
    claimTableLeaseScoped.calls.length = 0;
    releaseTableLeaseScoped.calls.length = 0;
  });

  afterEach(() => {
    vi.useRealTimers();
    resetMemoryLeasesForTest();
  });

  it('claims a lease and shows it as active for the same terminal', () => {
    const { result } = renderHook(() => useTabLeases());
    expect(result.current.getConflict('tab-1')).toBeNull();
    act(() => {
      void result.current.claimLease('tab-1', 'Table 1');
    });
    expect(result.current.leases['tab-1']?.tableNumber).toBe('Table 1');
    expect(result.current.getConflict('tab-1')).toBeNull();
    expect(result.current.leases['tab-1']?.terminalId).toBe(result.current.currentTerminalId);
  });

  it('shows a conflict when a different terminal holds the lease', () => {
    const { result } = renderHook(() => useTabLeases());
    const lease = {
      tabId: 'tab-2',
      tableNumber: 'Table 2',
      terminalId: 'other-terminal',
      terminalName: 'Bar terminal',
      timestamp: Date.now(),
      expiresAt: Date.now() + TAB_LEASE_DURATION_MS,
    };
    act(() => {
      window.dispatchEvent(new CustomEvent('kasirmu:tabs:lease-acquired', { detail: lease }));
    });
    expect(result.current.getConflict('tab-2')?.terminalId).toBe('other-terminal');
    expect(result.current.getConflict('tab-2')?.terminalName).toBe('Bar terminal');
  });

  it('expires a lease after TAB_LEASE_DURATION_MS', () => {
    const { result } = renderHook(() => useTabLeases());
    const lease = {
      tabId: 'tab-3',
      terminalId: 'other-terminal',
      terminalName: 'Bar terminal',
      timestamp: Date.now(),
      expiresAt: Date.now() + TAB_LEASE_DURATION_MS,
    };
    act(() => {
      window.dispatchEvent(new CustomEvent('kasirmu:tabs:lease-acquired', { detail: lease }));
    });
    expect(result.current.getConflict('tab-3')).not.toBeNull();
    vi.advanceTimersByTime(TAB_LEASE_DURATION_MS + 10_000);
    act(() => {});
    expect(result.current.getConflict('tab-3')).toBeNull();
  });

  it('shows a conflict when the LAN bridge delivers tables:lock-acquired for a held tab', async () => {
    const { result } = renderWithWorkspace();
    await act(async () => {});

    const handler = tauriListeners.get('tables:lock-acquired');
    expect(handler, 'hook must listen to the LAN lock-acquired event').toBeDefined();

    const acquiredAt = new Date(Date.now() - 1000).toISOString();
    act(() => {
      handler?.({
        payload: {
          table_id: 'table-7',
          terminal_id: 'terminal-ipad-waiter',
          terminal_label: 'Waiter iPad 1',
          held_cart_id: 'sale-42',
          lease_ttl_ms: 300_000,
          acquired_at: acquiredAt,
        },
      });
    });

    const conflict = result.current.getConflict('sale-42');
    expect(conflict).not.toBeNull();
    expect(conflict?.terminalId).toBe('terminal-ipad-waiter');
    expect(conflict?.terminalName).toBe('Waiter iPad 1');
    expect(conflict?.tabId).toBe('sale-42');
    expect(conflict?.expiresAt).toBe(Date.parse(acquiredAt) + 300_000);
  });

  it('clears the LAN conflict when tables:lock-released arrives', async () => {
    const { result } = renderWithWorkspace();
    await act(async () => {});

    const acquired = tauriListeners.get('tables:lock-acquired');
    const released = tauriListeners.get('tables:lock-released');
    expect(acquired).toBeDefined();
    expect(released).toBeDefined();

    act(() => {
      acquired?.({
        payload: {
          table_id: 'table-7',
          terminal_id: 'terminal-ipad-waiter',
          terminal_label: 'Waiter iPad 1',
          held_cart_id: 'sale-42',
          lease_ttl_ms: 300_000,
          acquired_at: new Date().toISOString(),
        },
      });
    });
    expect(result.current.getConflict('sale-42')).not.toBeNull();

    act(() => {
      released?.({
        payload: {
          table_id: 'table-7',
          terminal_id: 'terminal-ipad-waiter',
          released_at: new Date().toISOString(),
        },
      });
    });
    expect(result.current.getConflict('sale-42')).toBeNull();
  });

  it('claims and releases through the LAN Tauri command, not a dead event', async () => {
    const { result } = renderWithWorkspace();
    await act(async () => {});
    const sessionToken = result.current.sessionToken;

    await act(async () => {
      await result.current.claimLease('sale-99', 'Table 9');
    });

    expect(claimTableLeaseScoped).toHaveBeenCalledTimes(1);
    expect(claimTableLeaseScoped.calls[0]?.cmd).toBe('claim_table_lease_scoped');
    expect(claimTableLeaseScoped.calls[0]?.payload).toMatchObject({
      sessionToken,
      tabId: 'sale-99',
      tableNumber: 'Table 9',
    });

    await act(async () => {
      await result.current.releaseLease('sale-99');
    });
    expect(releaseTableLeaseScoped).toHaveBeenCalledTimes(1);
    expect(releaseTableLeaseScoped.calls[0]?.cmd).toBe('release_table_lease_scoped');
    expect(releaseTableLeaseScoped.calls[0]?.payload).toMatchObject({
      sessionToken,
      tabId: 'sale-99',
    });
  });
});
