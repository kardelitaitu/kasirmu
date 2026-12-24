/**
 * Concurrency lease for open bills / restaurant dining tabs.
 *
 * Implements optimistic conflict prevention across multi-terminal setups:
 * When a terminal resumes/edits a tab, it claims a temporary lease through
 * the Rust LAN bridge (`claim_table_lease_scoped`) so every peer terminal on
 * the LAN learns about it (`tables:lock-acquired`). Other terminals detect the
 * active lease and warn waitstaff before they accidentally overwrite or
 * duplicate lines.
 */
import { useCallback, useEffect, useState } from 'react';
import { listen, emit, isTauriWebview } from '@/api/tauri';
import { claimTableLeaseScoped, releaseTableLeaseScoped } from '@/api/tables';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useAuth } from '@/contexts/AuthContext';

export interface TabLease {
  tabId: string;
  tableNumber?: string;
  terminalId: string;
  terminalName: string;
  timestamp: number;
  expiresAt: number;
}

export const TAB_LEASE_DURATION_MS = 60_000; // 60 seconds auto-expiry

/** Wire shape emitted by the Rust LAN bridge (`TableLockAcquired`, snake_case). */
interface TableLockAcquiredWire {
  table_id: string;
  terminal_id: string;
  terminal_label?: string | null;
  held_cart_id?: string | null;
  lease_ttl_ms?: number;
  acquired_at: string;
}

/** Wire shape emitted by the Rust LAN bridge (`TableLockReleased`, snake_case). */
interface TableLockReleasedWire {
  table_id: string;
  terminal_id: string;
  released_at: string;
}

/** Lease key shared by the LAN wire and the UI tab ids: the held cart/sale wins. */
function wireLeaseKey(wire: { table_id: string; held_cart_id?: string | null }): string {
  return wire.held_cart_id || wire.table_id;
}

// Local in-memory registry shared across components in the same window
let memoryLeases: Record<string, TabLease> = {};
// Lease keys this window claimed itself. The LAN bridge echoes our own claim
// back as `tables:lock-acquired` carrying the registered terminal row id (or
// the "local-terminal" fallback) — not the hostname the hook calls
// `currentTerminalId` — so the id comparison alone would flag our own echo as
// a foreign conflict.
let ownHeldKeys = new Set<string>();
// Remembers which lease key a table id maps to so a release (which carries
// only `table_id` when no held cart is published) removes the right entry.
let tableLeaseKeys: Record<string, string> = {};
const listeners = new Set<() => void>();

function notifyListeners() {
  listeners.forEach((fn) => fn());
}

/** Test utility to reset in-memory leases between unit tests */
export function resetMemoryLeasesForTest() {
  memoryLeases = {};
  tableLeaseKeys = {};
  ownHeldKeys = new Set();
  notifyListeners();
}

function useWorkspaceIfAvailable() {
  try {
    return useWorkspace();
  } catch {
    return null;
  }
}

function useAuthIfAvailable() {
  try {
    return useAuth();
  } catch {
    return null;
  }
}

export function useTabLeases() {
  const workspace = useWorkspaceIfAvailable();
  const auth = useAuthIfAvailable();
  const [leases, setLeases] = useState<Record<string, TabLease>>(memoryLeases);

  const currentTerminalId = workspace?.terminalId || 'local-terminal';
  const currentTerminalName =
    workspace?.activeInstance?.name || auth?.session?.display_name || 'Terminal';
  const sessionToken = workspace?.sessionToken || '';

  // Broadcast event across Tauri LAN and window custom events
  const broadcastEvent = useCallback(
    async (eventName: string, payload: unknown) => {
      if (typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent(`kasirmu:${eventName}`, { detail: payload }),
        );
      }
      if (isTauriWebview()) {
        try {
          await emit(eventName, payload);
        } catch {
          // Fallback or headless environment
        }
      }
    },
    [],
  );

  useEffect(() => {
    const handleUpdate = () => {
      // Purge expired leases
      const now = Date.now();
      const valid: Record<string, TabLease> = {};
      for (const [id, lease] of Object.entries(memoryLeases)) {
        if (lease.expiresAt > now) {
          valid[id] = lease;
        }
      }
      memoryLeases = valid;
      setLeases({ ...valid });
    };

    listeners.add(handleUpdate);

    // Tauri listener for lease acquired (same-window legacy path)
    let unlistenAcquired: (() => void) | undefined;
    listen<TabLease>('tabs:lease-acquired', (event) => {
      if (event.payload && event.payload.tabId) {
        memoryLeases[event.payload.tabId] = event.payload;
        notifyListeners();
      }
    })
      .then((fn) => {
        unlistenAcquired = fn;
      })
      .catch(() => {});

    // Tauri listener for lease released (same-window legacy path)
    let unlistenReleased: (() => void) | undefined;
    listen<{ tabId: string }>('tabs:lease-released', (event) => {
      if (event.payload && event.payload.tabId) {
        delete memoryLeases[event.payload.tabId];
        notifyListeners();
      }
    })
      .then((fn) => {
        unlistenReleased = fn;
      })
      .catch(() => {});

    // LAN bridge: `TableSyncEvent::LockAcquired` arrives on this event name with
    // the Rust `TableLockAcquired` snake_case payload.
    let unlistenLockAcquired: (() => void) | undefined;
    listen<TableLockAcquiredWire>('tables:lock-acquired', (event) => {
      const wire = event.payload;
      if (!wire || !wire.table_id) return;
      // Our own claim echoes back over the LAN bridge; remember it locally but
      // never surface it as a conflict (`getConflict` ignores keys this window
      // holds and our terminal id).
      const key = wireLeaseKey(wire);
      const acquiredMs = wire.acquired_at ? Date.parse(wire.acquired_at) : Date.now();
      const ttl = wire.lease_ttl_ms ?? TAB_LEASE_DURATION_MS;
      const lease: TabLease = {
        tabId: key,
        tableNumber: wire.table_id,
        terminalId: wire.terminal_id,
        terminalName: wire.terminal_label || wire.terminal_id,
        timestamp: Number.isNaN(acquiredMs) ? Date.now() : acquiredMs,
        expiresAt: (Number.isNaN(acquiredMs) ? Date.now() : acquiredMs) + ttl,
      };
      memoryLeases[key] = lease;
      tableLeaseKeys[wire.table_id] = key;
      notifyListeners();
    })
      .then((fn) => {
        unlistenLockAcquired = fn;
      })
      .catch(() => {});

    // LAN bridge: `TableSyncEvent::LockReleased`.
    let unlistenLockReleased: (() => void) | undefined;
    listen<TableLockReleasedWire>('tables:lock-released', (event) => {
      const wire = event.payload;
      if (!wire || !wire.table_id) return;
      // The release frame carries only `table_id`; look up which lease key
      // was created for that table and remove it (plus any direct key) so a
      // released lock never lingers as a phantom conflict.
      const mapped = tableLeaseKeys[wire.table_id];
      if (mapped) {
        delete memoryLeases[mapped];
        ownHeldKeys.delete(mapped);
        delete tableLeaseKeys[wire.table_id];
      }
      const keys = [wireLeaseKey(wire), wire.table_id];
      for (const k of keys) {
        delete memoryLeases[k];
        ownHeldKeys.delete(k);
      }
      notifyListeners();
    })
      .then((fn) => {
        unlistenLockReleased = fn;
      })
      .catch(() => {});

    // DOM event listener for in-window updates
    const domAcquired = (e: Event) => {
      const lease = (e as CustomEvent<TabLease>).detail;
      if (lease && lease.tabId) {
        memoryLeases[lease.tabId] = lease;
        notifyListeners();
      }
    };
    const domReleased = (e: Event) => {
      const detail = (e as CustomEvent<{ tabId: string }>).detail;
      if (detail && detail.tabId) {
        delete memoryLeases[detail.tabId];
        notifyListeners();
      }
    };

    window.addEventListener('kasirmu:tabs:lease-acquired', domAcquired);
    window.addEventListener('kasirmu:tabs:lease-released', domReleased);

    // Periodic cleanup of expired leases every 10s
    const interval = setInterval(handleUpdate, 10_000);

    return () => {
      listeners.delete(handleUpdate);
      unlistenAcquired?.();
      unlistenReleased?.();
      unlistenLockAcquired?.();
      unlistenLockReleased?.();
      window.removeEventListener('kasirmu:tabs:lease-acquired', domAcquired);
      window.removeEventListener('kasirmu:tabs:lease-released', domReleased);
      clearInterval(interval);
    };
  }, []);

  const claimLease = useCallback(
    async (tabId: string, tableNumber?: string) => {
      if (!tabId) return;
      const now = Date.now();
      const lease: TabLease = {
        tabId,
        ...(tableNumber ? { tableNumber } : {}),
        terminalId: currentTerminalId,
        terminalName: currentTerminalName,
        timestamp: now,
        expiresAt: now + TAB_LEASE_DURATION_MS,
      };
      memoryLeases[tabId] = lease;
      ownHeldKeys.add(tabId);
      notifyListeners();
      // The Rust bridge is the cross-terminal transport: it records the lease
      // and publishes `table.lock_acquired` to every LAN peer. The in-window
      // event stays as the local fast path.
      if (isTauriWebview()) {
        try {
          await claimTableLeaseScoped(sessionToken, tabId, tableNumber ?? null);
        } catch {
          // Lease claims are advisory on a terminal without LAN; keep local state.
        }
      }
      await broadcastEvent('tabs:lease-acquired', lease);
    },
    [currentTerminalId, currentTerminalName, sessionToken, broadcastEvent],
  );

  const releaseLease = useCallback(
    async (tabId: string) => {
      if (!tabId) return;
      delete memoryLeases[tabId];
      ownHeldKeys.delete(tabId);
      notifyListeners();
      if (isTauriWebview()) {
        try {
          await releaseTableLeaseScoped(sessionToken, tabId);
        } catch {
          // Best-effort: TTL expiry is the backstop.
        }
      }
      await broadcastEvent('tabs:lease-released', { tabId });
    },
    [sessionToken, broadcastEvent],
  );

  const forceTakeover = useCallback(
    async (tabId: string, tableNumber?: string) => {
      await claimLease(tabId, tableNumber);
    },
    [claimLease],
  );

  const getConflict = useCallback(
    (tabId?: string | null): TabLease | null => {
      if (!tabId) return null;
      const lease = leases[tabId];
      if (!lease) return null;
      if (lease.expiresAt <= Date.now()) return null;
      if (ownHeldKeys.has(tabId)) return null;
      if (lease.terminalId === currentTerminalId) return null;
      return lease;
    },
    [leases, currentTerminalId],
  );

  return {
    leases,
    currentTerminalId,
    currentTerminalName,
    claimLease,
    releaseLease,
    forceTakeover,
    getConflict,
  };
}
