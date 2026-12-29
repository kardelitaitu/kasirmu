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
  const actual = await importOriginal<Record<string, unknown>>();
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
    // Expiry counts from receipt (the Rust tracker's rule), not from the
    // peer's acquired_at, which was a second before receipt here.
    expect(conflict?.expiresAt).toBe(Date.parse(acquiredAt) + 1000 + 300_000);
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

  it('does not report our own LAN lease echo as a foreign conflict', async () => {
    const { result } = renderWithWorkspace();
    await act(async () => {});

    // Claim locally first: the hook marks which lease keys this terminal owns.
    await act(async () => {
      await result.current.claimLease('sale-77', 'Table 7');
    });

    // The desktop bridge answers the claim by publishing a TableLockAcquired
    // whose terminal_id is the registered terminal row id (or the
    // "local-terminal" fallback), not the hostname the hook calls
    // currentTerminalId — so the identity comparison alone cannot tell that
    // this frame is our own echo.
    const acquired = tauriListeners.get('tables:lock-acquired');
    expect(acquired).toBeDefined();
    act(() => {
      acquired?.({
        payload: {
          table_id: 'Table 7',
          terminal_id: 'terminal-row-id-7',
          terminal_label: 'Counter 1',
          held_cart_id: 'sale-77',
          lease_ttl_ms: 300_000,
          acquired_at: new Date().toISOString(),
        },
      });
    });

    // Our own echo must NOT raise a conflict banner on the terminal that
    // claimed the lease...
    expect(result.current.getConflict('sale-77')).toBeNull();

    // ...but another terminal's claim on a different tab must still conflict.
    act(() => {
      acquired?.({
        payload: {
          table_id: 'table-8',
          terminal_id: 'terminal-row-id-9',
          terminal_label: 'Waiter iPad',
          held_cart_id: 'sale-88',
          lease_ttl_ms: 300_000,
          acquired_at: new Date().toISOString(),
        },
      });
    });
    expect(result.current.getConflict('sale-88')?.terminalId).toBe('terminal-row-id-9');
  });

  it('lets a foreign takeover claim raise a conflict again after the local lease is released', async () => {
    const { result } = renderWithWorkspace();
    await act(async () => {});
    await act(async () => {
      await result.current.claimLease('sale-77', 'Table 7');
    });
    await act(async () => {
      await result.current.releaseLease('sale-77');
    });

    const acquired = tauriListeners.get('tables:lock-acquired');
    act(() => {
      acquired?.({
        payload: {
          table_id: 'Table 7',
          terminal_id: 'terminal-row-id-9',
          terminal_label: 'Waiter iPad',
          held_cart_id: 'sale-77',
          lease_ttl_ms: 300_000,
          acquired_at: new Date().toISOString(),
        },
      });
    });
    expect(result.current.getConflict('sale-77')?.terminalId).toBe('terminal-row-id-9');
  });

  // ── Round 136: the legacy in-window pair, malformed LAN frames, and the
  //    bridge-absent arms. The eight cases above only ever delivered
  //    well-formed `tables:lock-*` frames over a Tauri webview that accepted
  //    every command, so five listeners and every fallback stayed dark.

  const legacy = (name: string, payload: unknown) => {
    const handler = tauriListeners.get(name);
    expect(handler, `hook must listen to ${name}`).toBeDefined();
    act(() => {
      handler?.({ payload });
    });
  };

  const domEvent = (name: string, detail: unknown) => {
    act(() => {
      window.dispatchEvent(new CustomEvent(`kasirmu:${name}`, { detail }));
    });
  };

  it('delivers the legacy in-window lease pair and ignores its empty frames', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    legacy('tabs:lease-acquired', { tabId: 'legacy-1', terminalId: 'other', terminalName: 'Peer', timestamp: Date.now(), expiresAt: Date.now() + 60_000 });
    expect(result.current.getConflict('legacy-1')?.terminalName).toBe('Peer');

    // A frame with no payload at all must be a no-op, not a crash.
    legacy('tabs:lease-acquired', null);
    legacy('tabs:lease-acquired', {});
    expect(result.current.leases['undefined']).toBeUndefined();

    legacy('tabs:lease-released', { tabId: 'legacy-1' });
    expect(result.current.getConflict('legacy-1')).toBeNull();
    legacy('tabs:lease-released', null);
    legacy('tabs:lease-released', {});
    expect(result.current.leases['legacy-1']).toBeUndefined();
  });

  it('ignores malformed LAN frames and defaults the fields a peer omitted', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    legacy('tables:lock-acquired', null);
    legacy('tables:lock-acquired', {});
    legacy('tables:lock-released', null);
    legacy('tables:lock-released', {});

    legacy('tables:lock-acquired', { table_id: 'table-bare', terminal_id: 'peer-2' });
    const bare = result.current.leases['table-bare'];
    expect(bare?.terminalName).toBe('peer-2');
    expect(bare?.expiresAt).toBeGreaterThanOrEqual(Date.now());
    expect(result.current.getConflict('table-bare')?.terminalId).toBe('peer-2');

    legacy('tables:lock-acquired', { table_id: 'table-bad-date', terminal_id: 'peer-3', acquired_at: 'not-a-date' });
    expect(Number.isNaN(result.current.leases['table-bad-date']!.timestamp)).toBe(false);
  });

  it('clears a plain table lease on release when no held cart was published', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    legacy('tables:lock-acquired', { table_id: 'table-plain', terminal_id: 'peer-4', acquired_at: new Date().toISOString() });
    expect(result.current.getConflict('table-plain')).not.toBeNull();

    legacy('tables:lock-released', { table_id: 'table-plain', terminal_id: 'peer-4', released_at: new Date().toISOString() });
    expect(result.current.getConflict('table-plain')).toBeNull();

    // A release for a table this window never mapped must not throw on the
    // undefined lookup (the LAN can deliver a release we never saw acquired).
    legacy('tables:lock-released', { table_id: 'table-never-seen', terminal_id: 'peer-4', released_at: new Date().toISOString() });
    expect(result.current.leases['table-never-seen']).toBeUndefined();
  });

  it('keeps a LAN lease whose terminal id is this terminal out of the conflict list', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    legacy('tables:lock-acquired', { table_id: 'table-self', terminal_id: result.current.currentTerminalId });
    expect(result.current.leases['table-self']).toBeDefined();
    expect(result.current.getConflict('table-self')).toBeNull();
  });

  it('answers an empty tab id with null, and forceTakeover claims like a claim', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    expect(result.current.getConflict(undefined)).toBeNull();
    expect(result.current.getConflict(null)).toBeNull();
    expect(result.current.getConflict('never-seen')).toBeNull();

    await act(async () => { await result.current.claimLease(''); });
    await act(async () => { await result.current.releaseLease(''); });
    expect(claimTableLeaseScoped).not.toHaveBeenCalled();
    expect(releaseTableLeaseScoped).not.toHaveBeenCalled();

    await act(async () => { await result.current.forceTakeover('tab-force', 'Table F'); });
    expect(result.current.leases['tab-force']?.tableNumber).toBe('Table F');
    expect(claimTableLeaseScoped).toHaveBeenCalledTimes(1);

    // No table number: the spread must omit the key rather than write undefined.
    await act(async () => { await result.current.claimLease('tab-bare'); });
    expect('tableNumber' in result.current.leases['tab-bare']!).toBe(false);
  });

  it('keeps the local lease when the bridge refuses, and skips the bridge off-webview', async () => {
    const { isTauriWebview } = await import('@/api/tauri');
    const webview = vi.mocked(isTauriWebview);
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    claimTableLeaseScoped.mockRejectedValueOnce(new Error('lan down'));
    await act(async () => { await result.current.claimLease('tab-refused', 'Table R'); });
    expect(result.current.leases['tab-refused']?.tableNumber).toBe('Table R');

    webview.mockReturnValue(false);
    await act(async () => { await result.current.claimLease('tab-offline'); });
    expect(claimTableLeaseScoped).toHaveBeenCalledTimes(1);

    releaseTableLeaseScoped.mockRejectedValueOnce(new Error('lan down'));
    await act(async () => { await result.current.releaseLease('tab-refused'); });
    expect(releaseTableLeaseScoped).not.toHaveBeenCalled();

    webview.mockReturnValue(true);
    releaseTableLeaseScoped.mockRejectedValueOnce(new Error('lan down'));
    await act(async () => { await result.current.releaseLease('tab-offline'); });
    expect(releaseTableLeaseScoped).toHaveBeenCalledTimes(1);
    expect(result.current.leases['tab-offline']).toBeUndefined();
  });

  it('ignores a DOM lease frame with no detail', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    domEvent('tabs:lease-acquired', null);
    domEvent('tabs:lease-acquired', {});
    domEvent('tabs:lease-released', null);
    domEvent('tabs:lease-released', {});
    expect(Object.keys(result.current.leases)).toHaveLength(0);
  });

  it('falls back to the local terminal when the workspace has no token or id', async () => {
    const { useWorkspace } = await import('@/contexts/WorkspaceContext');
    vi.mocked(useWorkspace).mockImplementationOnce(() => ({ sessionToken: '' } as never));
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    expect(result.current.currentTerminalId).toBe('local-terminal');
    await act(async () => { await result.current.claimLease('tab-anon'); });
    expect(claimTableLeaseScoped.calls[0]?.payload).toMatchObject({ sessionToken: '', tabId: 'tab-anon' });
  });

  it('survives a shell where every event registration rejects', async () => {
    const { listen } = await import('@/api/tauri');
    const listenMock = vi.mocked(listen);
    const original = listenMock.getMockImplementation();
    listenMock.mockRejectedValue(new Error('no bridge'));
    try {
      const view = renderHook(() => useTabLeases());
      await act(async () => {});
      expect(Object.keys(view.result.current.leases)).toHaveLength(0);
      // The unmount path must tolerate the missing unlisten handles.
      expect(() => view.unmount()).not.toThrow();
    } finally {
      listenMock.mockImplementation(original!);
    }
  });

  it('survives a tree with no workspace provider at all', async () => {
    const { useWorkspace } = await import('@/contexts/WorkspaceContext');
    vi.mocked(useWorkspace).mockImplementationOnce(() => { throw new Error('useWorkspace must be used within'); });
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});
    expect(result.current.currentTerminalId).toBe('local-terminal');
    expect(result.current.currentTerminalName).toBe('Terminal');
  });

  // The Rust tracker (crates/kasirmu-lan/src/table_sync.rs) owner-checks a
  // release (`release` only removes a lease held by the releasing terminal)
  // and normalises a wire TTL (zero/missing defaults to 300_000, anything
  // longer clamps to 600_000, expiry counted from receipt). The desktop and
  // mobile shells emit the RAW wire frame to this hook, so the hook must
  // apply the same rules or the UI registry diverges from the tracker: a
  // foreign/stale release erased the holder's conflict warning, and a peer
  // could mint a near-permanent phantom lock with a huge TTL or a
  // future-dated acquired_at.
  it('does not let a foreign terminal release another terminal lease', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});

    legacy('tables:lock-acquired', {
      table_id: 'table-foreign-release',
      terminal_id: 'holder-terminal',
      held_cart_id: 'sale-foreign-release',
      lease_ttl_ms: 300_000,
      acquired_at: new Date().toISOString(),
    });
    expect(result.current.getConflict('sale-foreign-release')?.terminalId).toBe('holder-terminal');

    legacy('tables:lock-released', {
      table_id: 'table-foreign-release',
      terminal_id: 'someone-else',
      released_at: new Date().toISOString(),
    });
    expect(result.current.getConflict('sale-foreign-release')?.terminalId).toBe('holder-terminal');

    legacy('tables:lock-released', {
      table_id: 'table-foreign-release',
      terminal_id: 'holder-terminal',
      released_at: new Date().toISOString(),
    });
    expect(result.current.getConflict('sale-foreign-release')).toBeNull();
    expect(result.current.leases['sale-foreign-release']).toBeUndefined();
  });

  it('does not let a foreign release erase this terminal own claimed lease', async () => {
    const { result } = renderWithWorkspace();
    await act(async () => {});
    await act(async () => {
      await result.current.claimLease('sale-own-release', 'Table Own');
    });
    expect(result.current.leases['sale-own-release']).toBeDefined();

    legacy('tables:lock-released', {
      table_id: 'sale-own-release',
      terminal_id: 'peer-terminal',
      released_at: new Date().toISOString(),
    });
    expect(result.current.leases['sale-own-release']).toBeDefined();
    expect(result.current.getConflict('sale-own-release')).toBeNull();
  });

  it('normalises a LAN lease TTL like the Rust tracker', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});
    const now = Date.now();

    // Zero states no duration: the tracker defaults it, it does not expire
    // the lease at the grant instant.
    legacy('tables:lock-acquired', {
      table_id: 'table-ttl-zero',
      terminal_id: 'peer-zero',
      lease_ttl_ms: 0,
      acquired_at: new Date(now).toISOString(),
    });
    expect(result.current.leases['table-ttl-zero']?.expiresAt).toBe(now + 300_000);
    expect(result.current.getConflict('table-ttl-zero')?.terminalId).toBe('peer-zero');

    // Missing TTL carries the same wire default the Rust serde layer applies.
    legacy('tables:lock-acquired', {
      table_id: 'table-ttl-missing',
      terminal_id: 'peer-missing',
      acquired_at: new Date(now).toISOString(),
    });
    expect(result.current.leases['table-ttl-missing']?.expiresAt).toBe(now + 300_000);

    // An over-long TTL clamps instead of minting a phantom lock.
    legacy('tables:lock-acquired', {
      table_id: 'table-ttl-huge',
      terminal_id: 'peer-huge',
      lease_ttl_ms: Number.MAX_SAFE_INTEGER,
      acquired_at: new Date(now).toISOString(),
    });
    expect(result.current.leases['table-ttl-huge']?.expiresAt).toBe(now + 600_000);
  });

  it('counts LAN lease expiry from receipt, not a peer clock', async () => {
    const { result } = renderHook(() => useTabLeases());
    await act(async () => {});
    const now = Date.now();

    legacy('tables:lock-acquired', {
      table_id: 'table-future-clock',
      terminal_id: 'peer-future',
      lease_ttl_ms: 300_000,
      acquired_at: new Date(now + 86_400_000).toISOString(),
    });
    expect(result.current.leases['table-future-clock']?.expiresAt).toBe(now + 300_000);
  });
});
