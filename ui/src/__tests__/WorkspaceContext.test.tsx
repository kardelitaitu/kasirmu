import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { useContext, useState } from 'react';
import { createContext } from 'react';
import type { ReactNode } from 'react';
import {
  WorkspaceProvider,
  useWorkspace,
  useWorkspaceScope,
} from '@/contexts/WorkspaceContext';
import type { LoginSessionDto, CreateSessionResult } from '@/api/staff';
import type { WorkspaceDto } from '@/api/workspaces';
import { ToastProvider } from '@/components';
import { withFluent } from '@/i18n/test-utils';
import { setShellKind } from '@/utils/shellKind';

// ── Opt out of the global WorkspaceContext stub ──────────────────────
// The setupFile installs a safe-default mock for useWorkspace and
// useWorkspaceScope so screens render without an explicit provider.
// This file exercises the real provider so it must NOT receive the
// stub. `vi.unmock` is hoisted to the top of the file and removes
// the mocking for this test file's module resolution.
vi.unmock('@/contexts/WorkspaceContext');

// ── Hoisted mock state ────────────────────────────────────────────────

const mocks = vi.hoisted(() => ({
  listWorkspaces: vi.fn(),
  listWorkspaceScreens: vi.fn(),
  resolveBootStore: vi.fn(),
  createSession: vi.fn(),
  destroySession: vi.fn(),
  refreshPickerTicket: vi.fn(),
  switchOrganization: vi.fn(),
  getDeviceId: vi.fn(),
}));

// ── Mock context for AuthContext ───────────────────────────────────────

interface MockAuthCtxValue {
  session: LoginSessionDto | null;
  pickerTicket: string | null;
  /**
   * Omitted by the shared MockAuthProvider below, which is why the picker
   * ticket can never move in most of this suite — see the "persisted picker
   * ticket" describe for the case that needs it wired.
   */
  updatePickerTicket?: (ticket: string) => void;
}

const MockAuthCtx = createContext<MockAuthCtxValue>({
  session: null,
  pickerTicket: null,
});

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => useContext(MockAuthCtx),
}));

// Mock API modules
vi.mock('@/api/workspaces', () => ({
  listWorkspaces: (...args: unknown[]) => mocks.listWorkspaces(...args),
  listWorkspaceScreens: (...args: unknown[]) => mocks.listWorkspaceScreens(...args),
  resolveBootStore: (...args: unknown[]) => mocks.resolveBootStore(...args),
}));

vi.mock('@/api/staff', () => ({
  createSession: (...args: unknown[]) => mocks.createSession(...args),
  destroySession: (...args: unknown[]) => mocks.destroySession(...args),
  // Previously absent from this mock, which meant every hot-swap test silently took the
  // `catch { /* use the existing ticket */ }` branch in swapSessionToken: calling an undefined
  // function throws, and the fallback is exactly the path that reads `pickerTicket`. Having it
  // here as a controllable fn is what makes both branches testable.
  refreshPickerTicket: (...args: unknown[]) => mocks.refreshPickerTicket(...args),
  // The tenant re-scope path (SaaS-3 L194). Absent from this mock until round 87,
  // which is why switchOrganization had never run: the import was undefined and
  // every call threw before the provider's own logic was reached.
  switchOrganization: (...args: unknown[]) => mocks.switchOrganization(...args),
}));

vi.mock('@/api/system', () => ({
  getDeviceId: (...args: unknown[]) => mocks.getDeviceId(...args),
}));

// ── Test data ─────────────────────────────────────────────────────────

const DEFAULT_SESSION: LoginSessionDto = {
  user_id: 'user-1',
  display_name: 'Alice',
  role_name: 'cashier',
  role_id: 'role-cashier',
  permissions: [],
};

function makeWorkspace(overrides: Partial<WorkspaceDto> = {}): WorkspaceDto {
  return {
    instance_id: 'inst-restaurant',
    type_key: 'restaurant-pos',
    store_id: 'store-1',
  store_name: 'Main Store',
  purpose_key: 'general',
  name: 'Restaurant POS',
    description: 'Restaurant terminal',
    icon: 'restaurant',
    layout_mode: 'fullscreen',
    colour: null,
    is_default: true,
    ...overrides,
  };
}

const STORE_POS: WorkspaceDto = {
  instance_id: 'inst-store',
  type_key: 'store-pos',
  store_id: 'store-1',
  store_name: 'Main Store',
  purpose_key: 'general',
  name: 'Store POS',
  description: 'Retail terminal',
  icon: 'store',
  layout_mode: 'fullscreen',
  colour: null,
  is_default: false,
};

function makeSessionResult(overrides: Partial<CreateSessionResult> = {}): CreateSessionResult {
  return {
    session_token: 'tok-abc-123',
    context: {
      userId: 'user-1',
      roleId: 'role-cashier',
      storeId: 'store-1',
      instanceId: 'inst-restaurant',
      typeKey: 'restaurant-pos',
      terminalId: '',
    },
    ...overrides,
  };
}

// Picker ticket the backend mints at login (audit-open-findings) — used by the
// pre-session picker until createSession returns the opaque token.
const DEFAULT_TICKET = 'ticket-abc';

function MockAuthProvider({
  children,
  session,
  pickerTicket = DEFAULT_TICKET,
}: {
  children: ReactNode;
  session: LoginSessionDto | null;
  pickerTicket?: string | null;
}) {
  return (
    <MockAuthCtx.Provider value={{ session, pickerTicket }}>
      {children}
    </MockAuthCtx.Provider>
  );
}

/**
 * An auth context whose picker ticket is REAL state with a real setter.
 *
 * The shared MockAuthProvider above hands down a static `pickerTicket` and no
 * `updatePickerTicket`, so `WorkspaceProvider`'s `updatePickerTicketFn` falls
 * back to the module-level no-op and the ticket never moves. Coverage that
 * depends on the ticket actually changing needs this provider instead.
 */
function LiveTicketAuthProvider({
  children,
  session,
  initialTicket,
}: {
  children: ReactNode;
  session: LoginSessionDto | null;
  initialTicket: string | null;
}) {
  const [ticket, setTicket] = useState<string | null>(initialTicket);
  return (
    <MockAuthCtx.Provider
      value={{ session, pickerTicket: ticket, updatePickerTicket: setTicket }}
    >
      {children}
    </MockAuthCtx.Provider>
  );
}

function renderWorkspaceHook(
  session: LoginSessionDto | null = DEFAULT_SESSION,
  // With no session there is no login → no picker ticket either (audit-open-findings).
  pickerTicket: string | null = session ? DEFAULT_TICKET : null,
) {
  // WorkspaceProvider localizes its error state, so the real provider
  // needs a Fluent ancestor (shared.ftl carries workspace-home-error-desc).
  const wrapper = ({ children }: { children: ReactNode }) =>
    withFluent(
      <MockAuthProvider session={session} pickerTicket={pickerTicket}>
        <WorkspaceProvider>{children}</WorkspaceProvider>
      </MockAuthProvider>,
    );
  return renderHook(
    () => ({ workspace: useWorkspace(), scope: useWorkspaceScope() }),
    { wrapper },
  );
}

// ── Helper: flush pending microtasks synchronously ────────────────────
// Replaces waitFor(() => expect(loading).toBe(false)) which polls at
// 50ms intervals. await act(async () => {}) flushes all pending
// microtasks (resolved mock promises + React state updates) in a
// single tick, eliminating the 50ms polling overhead per call.

async function flushAsync() {
  await act(async () => {});
}

// For multi-step async flows where a single flush might not suffice,
// use waitFor with a short interval instead of the default 50ms.
const FAST_WAIT = { interval: 5, timeout: 500 } as const;

// Asserts that loading has completed (loading === false) with fast polling.
// Strictly better than flushAsync() for initial-load waits because it
// preserves the safety assertion: if a future bug makes loading stay true
// forever, the test fails instead of passing with stale state.
// For null-session tests where loading may not transition, use flushAsync().
type HookResult = { current: { workspace: { loading: boolean } } };

async function waitForLoaded(result: HookResult) {
  await waitFor(() => {
    expect(result.current.workspace.loading).toBe(false);
  }, FAST_WAIT);
}

// ── Setup ──────────────────────────────────────────────────────────────

beforeEach(() => {
  setShellKind('desktop');
  mocks.resolveBootStore.mockResolvedValue({
    isBound: false,
    storeId: 'store-1',
    instanceId: null,
  });
  mocks.listWorkspaces.mockResolvedValue([makeWorkspace(), STORE_POS]);
  mocks.listWorkspaceScreens.mockResolvedValue([
    { screen_key: 'pos', sort_order: 1 },
    { screen_key: 'orders', sort_order: 2 },
  ]);
  mocks.createSession.mockResolvedValue(makeSessionResult());
  mocks.destroySession.mockResolvedValue(undefined);
  // Default to rejecting. Before this mock existed, refreshPickerTicket was `undefined`, so the
  // call threw synchronously into the same `catch` and every hot-swap test took the
  // "use the existing ticket" fallback. A rejected promise reaches the identical branch, so this
  // preserves the existing suite's behaviour while making the other branch reachable.
  mocks.refreshPickerTicket.mockRejectedValue(new Error('no refreshed ticket in this test'));
  mocks.getDeviceId.mockResolvedValue('');
  mocks.switchOrganization.mockResolvedValue({
    session_token: 'tok-org-2',
    context: { orgLabel: 'Acme Holdings' },
  });
});

afterEach(() => {
  setShellKind('desktop');
  vi.clearAllMocks();
});

// ── Tests ──────────────────────────────────────────────────────────────

describe('WorkspaceContext', () => {
  describe('initial state', () => {
    it('starts with null workspace and no error', () => {
      const { result } = renderWorkspaceHook();

      expect(result.current.workspace.activeWorkspace).toBeNull();
      expect(result.current.workspace.activeInstance).toBeNull();
      expect(result.current.workspace.error).toBeNull();
    });

    it('loads workspaces from API on mount with valid session', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(mocks.resolveBootStore).toHaveBeenCalled();
      expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'store-1');
      expect(result.current.workspace.availableWorkspaces).toHaveLength(2);
    });

    it('passes the device id to boot resolution for bound auto-boot', async () => {
      // A terminal with a stored device binding must auto-boot into its
      // bound store+instance; the device id has to reach resolve_boot_store.
      mocks.getDeviceId.mockResolvedValue('tablet-1');
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(mocks.resolveBootStore).toHaveBeenCalledWith('tablet-1');
      expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'store-1');
    });

    it('boot resolution receives undefined when no device id resolves', async () => {
      mocks.getDeviceId.mockRejectedValue(new Error('IPC unavailable'));
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(mocks.resolveBootStore).toHaveBeenCalledWith(undefined);
      expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'store-1');
    });

    it('does not load workspaces when session is null', async () => {
      const { result } = renderWorkspaceHook(null);

      await flushAsync();

      expect(mocks.listWorkspaces).not.toHaveBeenCalled();
      expect(result.current.workspace.availableWorkspaces).toEqual([]);
    });
  });

  describe('workspace selection', () => {
    it('sets activeWorkspace and syncs activeInstance', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });

      expect(result.current.workspace.activeWorkspace).toBe('restaurant-pos');
      expect(result.current.workspace.activeInstance?.type_key).toBe('restaurant-pos');
      expect(result.current.workspace.lastWorkspace).toBe('restaurant-pos');
    });

    it('sets activeInstance and syncs activeWorkspace', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveInstance(STORE_POS); });

      expect(result.current.workspace.activeWorkspace).toBe('store-pos');
      expect(result.current.workspace.activeInstance?.instance_id).toBe('inst-store');
    });

    it('clears selection but preserves lastWorkspace when setting null', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      act(() => { result.current.workspace.setActiveWorkspace(null); });

      expect(result.current.workspace.activeWorkspace).toBeNull();
      expect(result.current.workspace.activeInstance).toBeNull();
      // Contract (since 4fa7d14d): returning to the picker clears the
      // selection but keeps lastWorkspace so WorkspaceHome can highlight
      // the last-used card (workspace-card--active). Cleared only on a
      // fresh login/logout via handleSetActiveInstance(null).
      expect(result.current.workspace.lastWorkspace).toBe('restaurant-pos');
    });
  });

  describe('workspace screens', () => {
    it('handles race condition: stale listWorkspaceScreens does not overwrite new screens', async () => {
      let resolveScreensA!: (value: unknown) => void;
      const screensAPromise = new Promise((resolve) => { resolveScreensA = resolve; });

      // First call (for A) hangs; second call (for B) resolves immediately
      mocks.listWorkspaceScreens
        .mockImplementationOnce(() => screensAPromise)
        .mockImplementationOnce(() =>
          Promise.resolve([{ screen_key: 'pos', sort_order: 1 }]),
        );

      const { result } = renderWorkspaceHook();
      await waitForLoaded(result);

      // Select workspace A (triggers first listWorkspaceScreens call that hangs)
      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await flushAsync();

      // Switch to B while A's screens are still loading
      act(() => { result.current.workspace.setActiveInstance(STORE_POS); });

      // Wait for B's screens to resolve
      await waitFor(() => {
        expect(result.current.workspace.workspaceScreens).toEqual(['pos']);
      }, FAST_WAIT);

      // Now resolve A's deferred promise — the stale .then() must NOT overwrite
      await act(async () => { resolveScreensA!([{ screen_key: 'orders', sort_order: 1 }]); });

      // B's screens should still be 'pos' (not overwritten by A's 'orders')
      expect(result.current.workspace.workspaceScreens).toEqual(['pos']);
    });

    it('loads screens when an instance is activated', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });

      await waitFor(() => {
        expect(result.current.workspace.workspaceScreens).toEqual(['pos', 'orders']);
      }, FAST_WAIT);
      expect(mocks.listWorkspaceScreens).toHaveBeenCalledWith(
        'ticket-abc',
        'restaurant-pos',
        'store-1',
      );
    });

    it('clears screens when instance becomes null', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await waitFor(() => {
        expect(result.current.workspace.workspaceScreens.length).toBeGreaterThan(0);
      }, FAST_WAIT);

      act(() => { result.current.workspace.setActiveWorkspace(null); });

      expect(result.current.workspace.workspaceScreens).toEqual([]);
    });
  });

  describe('session token lifecycle', () => {
    it('mints an Android settings token from a real assigned instance when admin is absent', async () => {
      setShellKind('tablet');
      const { result } = renderWorkspaceHook();
      await waitForLoaded(result);
      await waitFor(() => expect(result.current.workspace.sessionToken).toBe('tok-abc-123'), FAST_WAIT);
      expect(mocks.createSession).toHaveBeenCalledWith(expect.objectContaining({
        store_id: 'store-1',
        instance_id: 'inst-restaurant',
        type_key: 'restaurant-pos',
        picker_ticket: DEFAULT_TICKET,
      }));
      // A scoped token must not open a POS screen or imply the user chose it.
      expect(result.current.workspace.activeWorkspace).toBeNull();
      expect(result.current.workspace.activeInstance).toBeNull();
    });

    it('does not mint a tablet token from a fabricated instance when the picker is empty', async () => {
      setShellKind('tablet');
      mocks.listWorkspaces.mockResolvedValue([]);
      const { result } = renderWorkspaceHook();
      await waitForLoaded(result);
      expect(result.current.workspace.sessionToken).toBeNull();
      expect(mocks.createSession).not.toHaveBeenCalled();
    });

    it('creates a session token when workspace is selected', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });

      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);
    });

    it('destroys old token and creates new one when switching workspace', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);

      mocks.createSession.mockResolvedValue(makeSessionResult({ session_token: 'tok-xyz' }));

      act(() => { result.current.workspace.setActiveWorkspace('store-pos'); });

      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-xyz');
      }, FAST_WAIT);
      expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
    });

    // ── A re-mint must never expose sessionToken === null ───────────────
    //
    // The mint effect used to `setSessionToken(null)` the moment it decided to
    // re-mint, then wait a full IPC round trip for `createSession`. Every
    // consumer that reads `sessionToken` observed null across that gap, and on
    // the tablet the gap is long enough to paint: the restaurant menu's
    // catalog load (`useProducts`) unmounted the product grid into its loading
    // skeleton and straight back. That is the flash the cashier sees when the
    // restaurant POS opens. The superseded token is now retired only once its
    // replacement is in hand, so no render sees the gap at all.
    it('keeps the superseded token on screen until the replacement is minted', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);

      // Hold the mint open so the window under test is observed directly
      // instead of raced: `createSession` is in flight and unresolved below.
      let releaseMint: ((value: CreateSessionResult) => void) | null = null;
      mocks.createSession.mockImplementation(
        () => new Promise<CreateSessionResult>((resolve) => { releaseMint = resolve; }),
      );

      act(() => { result.current.workspace.setActiveWorkspace('store-pos'); });

      await waitFor(() => {
        expect(mocks.createSession).toHaveBeenCalledTimes(2);
      }, FAST_WAIT);

      // The whole point: still the SUPERSEDED token, never null.
      expect(result.current.workspace.sessionToken).toBe('tok-abc-123');

      await act(async () => {
        releaseMint?.(makeSessionResult({ session_token: 'tok-xyz' }));
      });

      expect(result.current.workspace.sessionToken).toBe('tok-xyz');
      expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
    });
  });

  describe('switchStore', () => {
    it('destroys token, clears state, and re-resolves for new store', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);

      mocks.listWorkspaces.mockResolvedValue([STORE_POS]);

      act(() => { result.current.workspace.switchStore('store-2'); });

      expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
      expect(result.current.workspace.activeWorkspace).toBeNull();
      expect(result.current.workspace.resolvedStoreId).toBe('store-2');

      await waitForLoaded(result);
      expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'store-2');
    });
  });

  describe('swapSessionToken (ADR #6)', () => {
    it('preserves workspace and creates token with new user identity', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);

      mocks.createSession.mockResolvedValue(makeSessionResult({ session_token: 'tok-swapped' }));

      await act(async () => {
        await result.current.workspace.swapSessionToken('user-2', 'role-manager');
      });

      expect(result.current.workspace.activeWorkspace).toBe('restaurant-pos');
      expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
      expect(result.current.workspace.sessionToken).toBe('tok-swapped');
    });

    it('is a no-op when no instance is active', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      await act(async () => {
        await result.current.workspace.swapSessionToken('user-2', 'role-manager');
      });

      expect(mocks.destroySession).not.toHaveBeenCalled();
      expect(mocks.createSession).not.toHaveBeenCalled();
    });
  });

  describe('registered-only workspaces', () => {
    it('keeps an empty list when API returns empty (no demo fallback)', async () => {
      mocks.listWorkspaces.mockResolvedValue([]);

      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(result.current.workspace.availableWorkspaces).toEqual([]);
      expect(result.current.workspace.error).toBeNull();
    });

    it('clears the list and sets error when API throws (no demo fallback)', async () => {
      mocks.listWorkspaces.mockRejectedValue(new Error('IPC unavailable'));

      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(result.current.workspace.availableWorkspaces).toEqual([]);
      // The provider no longer holds hardcoded English: this copy resolves
      // through Fluent from shared.ftl `workspace-home-error-desc`, which the
      // withFluent wrapper loads. Asserting the resolved text keeps the test
      // honest about the key actually existing.
      expect(result.current.workspace.error).toBe(
        'Could not load your workspaces. Check your connection and try again.',
      );
    });
  });

  describe('retry', () => {
    it('re-fetches workspaces when retry is called', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      mocks.listWorkspaces.mockClear();
      act(() => { result.current.workspace.retry(); });

      expect(result.current.workspace.loading).toBe(true);

      await waitForLoaded(result);
      expect(mocks.listWorkspaces).toHaveBeenCalled();
    });

    it('is a no-op when roleId is empty (no session)', async () => {
      const { result } = renderWorkspaceHook(null);

      await flushAsync();

      mocks.listWorkspaces.mockClear();
      act(() => { result.current.workspace.retry(); });

      expect(mocks.listWorkspaces).not.toHaveBeenCalled();
    });
  });

  describe('useWorkspaceScope', () => {
    it('returns null when no workspace is active', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(result.current.scope).toBeNull();
    });

    it('returns scope derived from active instance', async () => {
      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveInstance(makeWorkspace()); });

      expect(result.current.scope).toEqual({
        storeId: 'store-1',
        instanceId: 'inst-restaurant',
        typeKey: 'restaurant-pos',
      });
    });
  });

  describe('boot store resolution', () => {
    it('falls back to default store when resolution fails', async () => {
      mocks.resolveBootStore.mockRejectedValue(new Error('no device binding'));

      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(result.current.workspace.resolvedStoreId).toBe('default');
      expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'default');
    });

    it('resolves store and loads workspaces for that store', async () => {
      mocks.resolveBootStore.mockResolvedValue({
        isBound: false,
        storeId: 'branch-5',
        instanceId: null,
      });
      mocks.listWorkspaces.mockResolvedValue([{ ...makeWorkspace(), store_id: 'branch-5', store_name: 'Branch 5' }]);

      const { result } = renderWorkspaceHook();

      await waitForLoaded(result);

      expect(result.current.workspace.resolvedStoreId).toBe('branch-5');
      expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'branch-5');
    });
  });

  // ── swapSessionToken reads the CURRENT picker ticket ──────────────────
  //
  // swapSessionToken is declared with `[], // stable — reads from refs` (WorkspaceContext.tsx:393),
  // and that comment is the whole point: the callback is deliberately dep-free because it is handed
  // to children whose identity must not churn. But it reads `pickerTicket` at :262, which is a value
  // from useAuth, not a ref -- so with no prior session token it sends whatever ticket existed the
  // first time the callback was built, straight into createSession's picker_ticket at :285. The
  // comment three lines above that read says the hot-swap user "needs a fresh ticket bound to THEIR
  // identity (not the previous user's)". A captured ticket is precisely the previous user's.
  describe('swapSessionToken picker ticket freshness', () => {
    function renderWithMutableTicket() {
      const ticketRef: { current: string | null } = { current: 'ticket-first-user' };
      const wrapper = ({ children }: { children: ReactNode }) =>
        withFluent(
          <MockAuthCtx.Provider value={{ session: DEFAULT_SESSION, pickerTicket: ticketRef.current }}>
            <WorkspaceProvider>{children}</WorkspaceProvider>
          </MockAuthCtx.Provider>,
        );
      const hook = renderHook(() => useWorkspace(), { wrapper });
      return { ...hook, ticketRef };
    }

    it('sends the ticket current at swap time, not the one captured when the callback was built', async () => {
      const { result, rerender, ticketRef } = renderWithMutableTicket();

      // A second cashier signs in behind the scenes and the auth context now carries a different
      // ticket. This is a re-render the provider must observe.
      ticketRef.current = 'ticket-second-user';
      await act(async () => {
        rerender();
      });

      await act(async () => {
        result.current.setActiveInstance(STORE_POS);
      });

      await act(async () => {
        await result.current.swapSessionToken('user-2', 'role-2');
      });

      const call = mocks.createSession.mock.calls.at(-1);
      const sent = (call?.[0] as { picker_ticket?: string } | undefined)?.picker_ticket;
      expect(sent).toBe('ticket-second-user');
    });
  });

  // ── A persisted picker ticket must not re-trigger the mint ────────────
  //
  // The mint effect refreshes the picker ticket and writes it back through
  // `updatePickerTicket`. With `pickerTicket` in that effect's dep array, the
  // write re-fired the effect over the instance it had just minted for: a
  // second createSession went out, and the first run's cleanup then discarded
  // its own result — so that second session stayed live server-side with
  // nobody holding the token. The ticket is now read through `pickerTicketRef`
  // and is no longer a dep, so one switch is one mint whether or not the
  // ticket moved.
  //
  // This case is the reason LiveTicketAuthProvider exists: with the shared
  // static-ticket provider the write is a no-op, so the self-trigger could
  // never be observed here.
  describe('a persisted picker ticket does not re-trigger the mint', () => {
    function renderWithLiveTicket() {
      const wrapper = ({ children }: { children: ReactNode }) =>
        withFluent(
          <LiveTicketAuthProvider session={DEFAULT_SESSION} initialTicket={DEFAULT_TICKET}>
            <WorkspaceProvider>{children}</WorkspaceProvider>
          </LiveTicketAuthProvider>,
        );
      return renderHook(() => ({ workspace: useWorkspace() }), { wrapper });
    }

    it('mints exactly once per switch when the refreshed ticket is persisted', async () => {
      const { result } = renderWithLiveTicket();
      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);
      const mintsBeforeSwitch = mocks.createSession.mock.calls.length;

      // A refresh that SUCCEEDS is the branch that writes the ticket back. The
      // suite default REJECTS, which never reaches `updatePickerTicket`.
      mocks.refreshPickerTicket.mockResolvedValue({ picker_ticket: 'ticket-refreshed' });
      mocks.createSession.mockResolvedValue(makeSessionResult({ session_token: 'tok-xyz' }));

      act(() => { result.current.workspace.setActiveWorkspace('store-pos'); });
      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-xyz');
      }, FAST_WAIT);

      // One mint for the switch — not one for the switch plus a second for the
      // ticket write that very switch performed.
      expect(mocks.createSession.mock.calls.length).toBe(mintsBeforeSwitch + 1);
    });
  });

  // The suite-wide default makes the refresh REJECT (the note at :209-213 explains why), so
  // every hot-swap case in this file has always taken the fallback branch. The branch that
  // ASSIGNS the refreshed ticket had no coverage at all -- and that is precisely the branch a
  // tablet could not reach either, until `refresh_picker_ticket` was registered (683c9f2b9).
  // One case per side of the `try`, so the next change to the fallback is a decision rather
  // than an accident.
  describe('swapSessionToken picker-ticket refresh', () => {
    async function swapWithPriorSession() {
      const { result } = renderWorkspaceHook();
      await waitForLoaded(result);
      act(() => {
        result.current.workspace.setActiveWorkspace('restaurant-pos');
      });
      await waitFor(() => {
        expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);
      mocks.createSession.mockResolvedValue(makeSessionResult({ session_token: 'tok-swapped' }));
      return result;
    }

    it('sends the refreshed ticket, not the login-time one, when the refresh succeeds', async () => {
      const result = await swapWithPriorSession();
      mocks.refreshPickerTicket.mockResolvedValue({ picker_ticket: 'ticket-refreshed' });

      await act(async () => {
        await result.current.workspace.swapSessionToken('user-2', 'role-manager');
      });

      // Refreshed against the token being replaced, not against the new identity: holding a
      // valid session is what proves the caller may have a ticket re-minted (ADR #4).
      expect(mocks.refreshPickerTicket).toHaveBeenCalledWith('tok-abc-123');
      const call = mocks.createSession.mock.calls.at(-1);
      const sent = (call?.[0] as { picker_ticket?: string } | undefined)?.picker_ticket;
      expect(sent).toBe('ticket-refreshed');
    });

    it('keeps the login-time ticket and says so when the refresh fails', async () => {
      const result = await swapWithPriorSession();
      const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});

      try {
        await act(async () => {
          await result.current.workspace.swapSessionToken('user-2', 'role-manager');
        });

        const call = mocks.createSession.mock.calls.at(-1);
        const sent = (call?.[0] as { picker_ticket?: string } | undefined)?.picker_ticket;
        expect(sent).toBe(DEFAULT_TICKET);
        // The swap still proceeds. Whether a stale ticket should ABORT it is the question
        // T15 deliberately leaves open, so no test here may freeze the answer either way --
        // this one pins only that the fallback is what runs, and that it announces itself.
        expect(result.current.workspace.sessionToken).toBe('tok-swapped');
        expect(warn).toHaveBeenCalledWith(
          expect.stringContaining('picker-ticket refresh failed'),
          expect.anything(),
        );
      } finally {
        // afterEach only clearAllMocks(), which does not restore spies; leaking a silenced
        // console.warn would mute the rest of this file's diagnostics.
        warn.mockRestore();
      }
    });
  });

  // ── A failed server-side session teardown must be observable ───────────────
  //
  // Four sites in WorkspaceContext destroy the server-side session and swallow the
  // rejection (`destroySession(token).catch(() => {})`). On a shared POS terminal the
  // operator then sees a signed-out screen while the server session can still be live
  // for the next person at the till. The change under test is ONLY the silence: each
  // case asserts (a) the failure is REPORTED, in this file's message shape
  // (`"WorkspaceContext: <what failed>", err`, the shape used for its four degraded
  // reads -- "failed to list workspaces", "picker-ticket refresh failed", "failed to
  // create session token", "boot store resolution failed") but at ERROR level -- a
  // session that may still be live
  // on the till the next operator stands at is a security event, not a degraded read,
  // so it does not get to share a volume with "failed to list workspaces" -- and (b)
  // the local token clear and the navigation that follows it are unchanged. Nothing
  // here may require a retry, a UI state or a toast.
  describe('failed server-side session teardown', () => {
    const TEARDOWN = 'server-side session teardown failed';

    /**
     * The LEVEL is part of the contract, so the spy captures both: `console.error`
     * must carry the teardown failure and `console.warn` must not. A text-only spy on
     * whichever level the code happens to use passes either way -- that is the hole
     * `expectReportedAtErrorLevel` closes. Both are restored in the test's `finally`:
     * afterEach only clearAllMocks(), which does not unspy, and a leaked silenced
     * console.error would mute the rest of this file.
     */
    function spyLevels() {
      const error = vi.spyOn(console, 'error').mockImplementation(() => {});
      const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
      return {
        error,
        warn,
        restore: () => {
          error.mockRestore();
          warn.mockRestore();
        },
      };
    }

    function expectReportedAtErrorLevel(log: ReturnType<typeof spyLevels>) {
      expect(log.error).toHaveBeenCalledWith(
        expect.stringContaining(TEARDOWN),
        expect.anything(),
      );
      expect(log.warn).not.toHaveBeenCalledWith(
        expect.stringContaining(TEARDOWN),
        expect.anything(),
      );
    }

    /** The auth session is mutable so a test can walk the provider through a logout. */
    function renderWithMutableSession() {
      const sessionRef: { current: LoginSessionDto | null } = {
        current: DEFAULT_SESSION,
      };
      const wrapper = ({ children }: { children: ReactNode }) =>
        withFluent(
          <MockAuthCtx.Provider
            value={{
              session: sessionRef.current,
              pickerTicket: sessionRef.current ? DEFAULT_TICKET : null,
            }}
          >
            <WorkspaceProvider>{children}</WorkspaceProvider>
          </MockAuthCtx.Provider>,
        );
      const hook = renderHook(() => useWorkspace(), { wrapper });
      return { ...hook, sessionRef };
    }

    /** Renders the provider and mints a token for the restaurant instance. */
    async function withLiveToken() {
      const view = renderWithMutableSession();
      await waitFor(() => {
        expect(view.result.current.availableWorkspaces).toHaveLength(2);
      }, FAST_WAIT);
      act(() => {
        view.result.current.setActiveWorkspace('restaurant-pos');
      });
      await waitFor(() => {
        expect(view.result.current.sessionToken).toBe('tok-abc-123');
      }, FAST_WAIT);
      expect(mocks.destroySession).not.toHaveBeenCalled();
      return view;
    }

    function rejectingTeardown() {
      mocks.destroySession.mockRejectedValue(
        new Error('destroy_session rejected (simulated)'),
      );
    }

    // Site 1 of 4 (the brief's :266) -- the login/logout reset effect.
    it('logout: reports a failed teardown and still clears the local token', async () => {
      const log = spyLevels();
      try {
        const { result, rerender, sessionRef } = await withLiveToken();
        rejectingTeardown();

        sessionRef.current = null; // the operator signed out
        await act(async () => {
          rerender();
        });
        await flushAsync();

        // Behaviour unchanged: the local token is cleared regardless of the IPC result.
        expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
        expect(result.current.sessionToken).toBeNull();
        // The only thing that changed: the failure is no longer silent -- and it is
        // silent-or-error, never a warning sharing the degraded reads' volume.
        expectReportedAtErrorLevel(log);
      } finally {
        log.restore();
      }
    });

    // Site 2 of 4 (the brief's :325) -- switchStore.
    it('switchStore: reports a failed teardown and still completes the switch', async () => {
      const log = spyLevels();
      try {
        const { result } = await withLiveToken();
        rejectingTeardown();

        act(() => {
          result.current.switchStore('store-2');
        });
        await flushAsync();

        // Behaviour unchanged: local clear + navigation to the new store.
        expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
        expect(result.current.sessionToken).toBeNull();
        expect(result.current.resolvedStoreId).toBe('store-2');
        expectReportedAtErrorLevel(log);
      } finally {
        log.restore();
      }
    });

    // Site 3 of 4 (the brief's :384) -- swapSessionToken, the ADR #6 hot-swap on a
    // shared touchscreen.
    it('swapSessionToken: reports a failed teardown and still completes the swap', async () => {
      const log = spyLevels();
      try {
        const { result } = await withLiveToken();
        rejectingTeardown();
        mocks.createSession.mockResolvedValue(
          makeSessionResult({ session_token: 'tok-swapped' }),
        );

        await act(async () => {
          await result.current.swapSessionToken('user-2', 'role-manager');
        });

        // Behaviour unchanged: the swap finishes on the new cashier's token.
        expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
        expect(result.current.sessionToken).toBe('tok-swapped');
        expectReportedAtErrorLevel(log);
      } finally {
        log.restore();
      }
    });

    // Site 4 of 4 (the brief's :600) -- the token-creation effect re-entering with a
    // previous token.
    it('re-minting on a new workspace: reports a failed teardown of the previous token', async () => {
      const log = spyLevels();
      try {
        const { result } = await withLiveToken();
        rejectingTeardown();
        mocks.createSession.mockResolvedValue(
          makeSessionResult({ session_token: 'tok-xyz' }),
        );

        act(() => {
          result.current.setActiveWorkspace('store-pos');
        });
        await waitFor(() => {
          expect(result.current.sessionToken).toBe('tok-xyz');
        }, FAST_WAIT);
        await flushAsync();

        // Behaviour unchanged: the old token is dropped and the new one minted.
        expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
        expect(result.current.sessionToken).toBe('tok-xyz');
        expectReportedAtErrorLevel(log);
      } finally {
        log.restore();
      }
    });
  });
});

// ── Round 87: the mint's failure surface, the retry lever, the tenant re-scope,
//    the picker-absent paths and the swap-in-flight skip ─────────────────────

const SESSION_ERROR_COPY =
  'Could not start the session for this workspace. Check the details and try again.';

function renderWorkspaceHookWithToast(
  session: LoginSessionDto | null = DEFAULT_SESSION,
  pickerTicket: string | null = session ? DEFAULT_TICKET : null,
) {
  // ToastProvider is what makes `useToastIfAvailable` answer a queue instead of
  // null, so the failure surface has both halves: the durable `sessionError`
  // state and the transient toast.
  const wrapper = ({ children }: { children: ReactNode }) =>
    withFluent(
      <MockAuthProvider session={session} pickerTicket={pickerTicket}>
        <ToastProvider>
          <WorkspaceProvider>{children}</WorkspaceProvider>
        </ToastProvider>
      </MockAuthProvider>,
    );
  return renderHook(
    () => ({ workspace: useWorkspace(), scope: useWorkspaceScope() }),
    { wrapper },
  );
}

describe('WorkspaceContext — the failed mint and the switches around it', () => {
  it('reports a failed create_session durably, in a toast and on the console', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    try {
      mocks.createSession.mockRejectedValue(new Error('denied by plan'));
      const { result } = renderWorkspaceHookWithToast();
      await waitForLoaded(result);

      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await flushAsync();

      // The durable surface the shell's boot badges render...
      expect(result.current.workspace.sessionError).toBe(SESSION_ERROR_COPY);
      // ...and no half-minted token left behind.
      expect(result.current.workspace.sessionToken).toBeNull();
      expect(warn).toHaveBeenCalledWith(
        'WorkspaceContext: failed to create session token',
        expect.any(Error),
      );
    } finally {
      warn.mockRestore();
    }
  });

  it('re-mints for the same instance when the operator retries the failure', async () => {
    mocks.createSession
      .mockRejectedValueOnce(new Error('stale picker ticket'))
      .mockResolvedValue(makeSessionResult());
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();
    expect(result.current.workspace.sessionError).toBe(SESSION_ERROR_COPY);

    act(() => { result.current.workspace.retrySessionToken?.(); });
    await flushAsync();

    expect(mocks.createSession).toHaveBeenCalledTimes(2);
    expect(result.current.workspace.sessionToken).toBe('tok-abc-123');
    expect(result.current.workspace.sessionError).toBeNull();
    // The retry replays the SAME instance it failed on, not the picker's first one.
    const second = mocks.createSession.mock.calls[1]?.[0] as Record<string, unknown>;
    expect(second['instance_id']).toBe('inst-restaurant');
  });

  it('does nothing when a retry is asked for before any attempt was made', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.retrySessionToken?.(); });
    await flushAsync();

    // No remembered instance means no replay: a retry lever that minted anyway
    // would create a session for a workspace the operator never opened.
    expect(mocks.createSession).not.toHaveBeenCalled();
  });

  it('switchOrganization refuses without a token and re-scopes with one', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    await act(async () => { await result.current.workspace.switchOrganization?.('org-2', '1234'); });
    expect(mocks.switchOrganization).not.toHaveBeenCalled();

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();
    expect(result.current.workspace.sessionToken).toBe('tok-abc-123');

    await act(async () => { await result.current.workspace.switchOrganization?.('org-2', '1234'); });

    expect(mocks.switchOrganization).toHaveBeenCalledWith({
      sessionToken: 'tok-abc-123',
      orgId: 'org-2',
      pin: '1234',
    });
    // Invalidate-then-mint: the provider never destroys, it adopts the new token
    // and repaints the display-only org label from the answer's context.
    expect(mocks.destroySession).not.toHaveBeenCalled();
    expect(result.current.workspace.sessionToken).toBe('tok-org-2');
    expect(result.current.workspace.orgLabel).toBe('Acme Holdings');
  });

  it('switchStore repoints the boot store even when there is no token to retire', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);
    mocks.listWorkspaces.mockClear();

    act(() => { result.current.workspace.switchStore('store-9'); });
    await flushAsync();

    expect(mocks.destroySession).not.toHaveBeenCalled();
    expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'store-9');
    expect(result.current.workspace.resolvedStoreId).toBe('store-9');
    expect(result.current.workspace.loading).toBe(false);
  });

  it('a store switch with no picker ticket reads nothing and settles', async () => {
    const { result } = renderWorkspaceHook(DEFAULT_SESSION, null);
    await flushAsync();
    mocks.listWorkspaces.mockClear();

    act(() => { result.current.workspace.switchStore('store-9'); });
    await flushAsync();

    // fetchWorkspaces returns at its first line without a ticket, so the
    // switch must still clear `loading` through its finally rather than hang.
    expect(mocks.listWorkspaces).not.toHaveBeenCalled();
    expect(result.current.workspace.loading).toBe(false);
  });

  it('clears the screens on an empty answer and on a refused read', async () => {
    mocks.listWorkspaceScreens.mockResolvedValueOnce([]);
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();
    expect(result.current.workspace.workspaceScreens).toEqual([]);

    mocks.listWorkspaceScreens.mockRejectedValueOnce(new Error('screens unavailable'));
    act(() => { result.current.workspace.setActiveWorkspace('store-pos'); });
    await flushAsync();
    expect(result.current.workspace.workspaceScreens).toEqual([]);
  });

  it('mints against an empty ticket and survives a device-id failure when none arrived', async () => {
    // No picker ticket at all: the boot effect reads nothing, so the instance has
    // to be set directly. Both the mint's ticket fallback and the device-id
    // failure arm sit on this path.
    mocks.getDeviceId.mockRejectedValue(new Error('IPC unavailable'));
    const { result } = renderWorkspaceHook(DEFAULT_SESSION, null);
    await flushAsync();

    act(() => { result.current.workspace.setActiveInstance(STORE_POS); });
    await flushAsync();

    const mintArgs = mocks.createSession.mock.calls[0]?.[0] as Record<string, unknown>;
    expect(mintArgs['picker_ticket']).toBe('');
    expect(mintArgs['terminal_id']).toBe('');
    expect(result.current.workspace.sessionToken).toBe('tok-abc-123');

    // The same two fallbacks inside swapSessionToken.
    await act(async () => { await result.current.workspace.swapSessionToken('user-2', 'role-2'); });
    const swapArgs = mocks.createSession.mock.calls[1]?.[0] as Record<string, unknown>;
    expect(swapArgs['picker_ticket']).toBe('');
    expect(swapArgs['terminal_id']).toBe('');
  });

  it('abandons the mint when the screen goes away during the ticket refresh', async () => {
    let releaseRefresh: ((value: { picker_ticket: string }) => void) | null = null;
    mocks.refreshPickerTicket.mockImplementationOnce(
      () => new Promise((resolve) => { releaseRefresh = resolve; }),
    );
    const { result, unmount } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();
    expect(mocks.createSession).toHaveBeenCalledTimes(1);

    // A second instance with a live token sends the effect through the refresh.
    act(() => { result.current.workspace.setActiveInstance(STORE_POS); });
    await flushAsync();
    unmount();

    await act(async () => {
      releaseRefresh?.({ picker_ticket: 'ticket-refreshed' });
      await Promise.resolve();
    });

    // Cancelled: the refresh answer must not mint a session for an unmounted tree.
    expect(mocks.createSession).toHaveBeenCalledTimes(1);
  });

  it('does not mint a second session while a hot swap is in flight', async () => {
    let releaseRefresh: ((value: { picker_ticket: string }) => void) | null = null;
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();
    expect(mocks.createSession).toHaveBeenCalledTimes(1);

    mocks.refreshPickerTicket.mockImplementationOnce(
      () => new Promise((resolve) => { releaseRefresh = resolve; }),
    );
    let swap: Promise<void> | null = null;
    act(() => { swap = result.current.workspace.swapSessionToken('user-2', 'role-2'); });

    // A workspace change lands mid-swap. The token effect must stand down
    // (isHotSwappingRef) and let the swap own the mint.
    act(() => { result.current.workspace.setActiveInstance(STORE_POS); });
    await act(async () => {
      releaseRefresh?.({ picker_ticket: 'ticket-refreshed' });
      await Promise.resolve();
    });
    await act(async () => { await swap; });

    expect(mocks.createSession).toHaveBeenCalledTimes(2);
  });

  it('clears the instance when the chosen key matches nothing in the list', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('kiosk'); });

    // A key the picker never returned must not keep whatever instance was there.
    expect(result.current.workspace.activeInstance).toBeNull();
    expect(result.current.workspace.lastWorkspace).toBe('kiosk');
  });

  it('keeps the selected instance when a refresh empties the list under it', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);
    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();

    mocks.listWorkspaces.mockResolvedValueOnce([]);
    act(() => { result.current.workspace.retry(); });
    await flushAsync();

    // The sync effect only clears on a cleared KEY; an empty list under a chosen
    // key leaves the instance in place (pinned so a future change is deliberate).
    expect(result.current.workspace.availableWorkspaces).toEqual([]);
    expect(result.current.workspace.activeInstance?.type_key).toBe('restaurant-pos');
  });
});

describe('WorkspaceContext — the guards around an unmounted provider', () => {
  function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
    return { promise, resolve, reject };
  }

  it('throws when the hook is used outside a provider', () => {
    expect(() => renderHook(() => useWorkspace())).toThrow(
      'useWorkspace must be used within a WorkspaceProvider',
    );
  });

  it('clearing the active instance also clears the workspace key and the card memory', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);
    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();

    act(() => { result.current.workspace.setActiveInstance(null); });
    expect(result.current.workspace.activeWorkspace).toBeNull();
    expect(result.current.workspace.lastWorkspace).toBeNull();

    // And the string convenience setter's null arm.
    act(() => { result.current.workspace.setActiveWorkspace('store-pos'); });
    act(() => { result.current.workspace.setActiveWorkspace(null); });
    expect(result.current.workspace.activeInstance).toBeNull();
  });

  it('carries the pending org hint into the mint and clears it afterwards', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setPendingOrgId?.('org-9'); });
    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();

    const args = mocks.createSession.mock.calls[0]?.[0] as Record<string, unknown>;
    expect(args['org_id']).toBe('org-9');

    // A routing hint is for ONE mint: the retry lever and later switches must not
    // replay it, so the provider clears it on success.
    act(() => { result.current.workspace.setActiveInstance(STORE_POS); });
    await flushAsync();
    const nextArgs = mocks.createSession.mock.calls[1]?.[0] as Record<string, unknown>;
    expect(nextArgs['org_id']).toBeUndefined();
  });

  it('keeps the org label empty when the re-scope answer has none', async () => {
    mocks.switchOrganization.mockResolvedValueOnce({
      session_token: 'tok-org-3',
      context: {},
    });
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);
    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();

    await act(async () => { await result.current.workspace.switchOrganization?.('org-3', '9999'); });

    expect(result.current.workspace.sessionToken).toBe('tok-org-3');
    expect(result.current.workspace.orgLabel).toBeNull();
  });

  it('surfaces a rejection that carries no detail at all', async () => {
    mocks.createSession.mockRejectedValue(null);
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();

    // A null rejection has no errorDetail, so the toast carries the message alone
    // rather than an empty 'Show detail' drawer.
    expect(result.current.workspace.sessionError).toBe(SESSION_ERROR_COPY);
  });

  it('a failed re-mint retires the superseded token and clears the screen token', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);
    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();
    expect(result.current.workspace.sessionToken).toBe('tok-abc-123');

    mocks.createSession.mockRejectedValueOnce(new Error('workspace denied'));
    act(() => { result.current.workspace.setActiveInstance(STORE_POS); });
    await flushAsync();

    // The old token was scoped to the PREVIOUS workspace; the UI now shows this
    // one, so the token cannot survive the failed mint.
    expect(mocks.destroySession).toHaveBeenCalledWith('tok-abc-123');
    expect(result.current.workspace.sessionToken).toBeNull();
    expect(result.current.workspace.sessionError).toBe(SESSION_ERROR_COPY);
  });

  it('drops a mint that resolves after the provider unmounted', async () => {
    const mint = deferred<CreateSessionResult>();
    mocks.createSession.mockReturnValueOnce(mint.promise);
    const { result, unmount } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    // The mint is issued after the device-id await, so it has to be in flight
    // (and its handlers attached) BEFORE the unmount for the guard to be the
    // thing this case exercises.
    await flushAsync();
    expect(mocks.createSession).toHaveBeenCalledTimes(1);
    unmount();
    await act(async () => {
      mint.resolve(makeSessionResult({ session_token: 'tok-late' }));
      await Promise.resolve();
    });

    // No state write after unmount, and no teardown of a session nobody holds.
    expect(mocks.destroySession).not.toHaveBeenCalled();
  });

  it('drops a mint that rejects after the provider unmounted', async () => {
    const mint = deferred<CreateSessionResult>();
    mocks.createSession.mockReturnValueOnce(mint.promise);
    const { result, unmount } = renderWorkspaceHook();
    await waitForLoaded(result);

    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await flushAsync();
    expect(mocks.createSession).toHaveBeenCalledTimes(1);
    unmount();
    await act(async () => {
      mint.reject(new Error('late denial'));
      await Promise.resolve();
    });

    expect(mocks.destroySession).not.toHaveBeenCalled();
  });

  it('ignores a list read that fails after unmount', async () => {
    const read = deferred<WorkspaceDto[]>();
    mocks.listWorkspaces.mockReturnValueOnce(read.promise);
    const { result, unmount } = renderWorkspaceHook();
    // The boot effect is already awaiting this read.
    await waitFor(() => { expect(mocks.listWorkspaces).toHaveBeenCalled(); }, FAST_WAIT);
    unmount();

    await act(async () => {
      read.reject(new Error('late failure'));
      await Promise.resolve();
    });
    // Nothing to assert beyond 'it did not throw and no error state survived':
    // the cancelled catch arm is the subject.
    expect(result.current.workspace.error).toBeNull();
  });

  it('ignores a boot resolution that fails after unmount', async () => {
    const boot = deferred<{ isBound: boolean; storeId: string; instanceId: string | null }>();
    mocks.resolveBootStore.mockReturnValueOnce(boot.promise);
    const { result, unmount } = renderWorkspaceHook();
    await waitFor(() => { expect(mocks.resolveBootStore).toHaveBeenCalled(); }, FAST_WAIT);
    unmount();

    await act(async () => {
      boot.reject(new Error('late boot failure'));
      await Promise.resolve();
    });
    expect(result.current.workspace.resolvedStoreId).toBe('default');
  });

  it('ignores a screens read that fails after unmount', async () => {
    const screens = deferred<{ screen_key: string; sort_order: number }[]>();
    const { result, unmount } = renderWorkspaceHook();
    await waitForLoaded(result);

    mocks.listWorkspaceScreens.mockReturnValueOnce(screens.promise);
    act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
    await waitFor(() => { expect(mocks.listWorkspaceScreens).toHaveBeenCalled(); }, FAST_WAIT);
    unmount();

    await act(async () => {
      screens.reject(new Error('late screens failure'));
      await Promise.resolve();
    });
    // The catch's own cancelled guard is the subject: no state write after unmount.
    expect(result.current.workspace.workspaceScreens).toEqual([]);
  });

  it('reports a failed retirement during a failed re-mint', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      const { result } = renderWorkspaceHook();
      await waitForLoaded(result);
      act(() => { result.current.workspace.setActiveWorkspace('restaurant-pos'); });
      await flushAsync();
      expect(result.current.workspace.sessionToken).toBe('tok-abc-123');

      // Both halves fail: the mint is refused AND the superseded token cannot be
      // retired. The session the server still holds belongs to the PREVIOUS
      // workspace, so this has to be loud.
      mocks.destroySession.mockRejectedValueOnce(new Error('teardown refused'));
      mocks.createSession.mockRejectedValueOnce(new Error('workspace denied'));
      act(() => { result.current.workspace.setActiveInstance(STORE_POS); });
      await flushAsync();

      expect(error).toHaveBeenCalledWith(
        expect.stringContaining('server-side session teardown failed (token re-mint)'),
        expect.any(Error),
      );
      expect(result.current.workspace.sessionError).toBe(SESSION_ERROR_COPY);
    } finally {
      error.mockRestore();
    }
  });

  it('a cleared key with an empty list is still a no-op in the string setter', async () => {
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    mocks.listWorkspaces.mockResolvedValueOnce([]);
    act(() => { result.current.workspace.retry(); });
    await flushAsync();
    expect(result.current.workspace.availableWorkspaces).toEqual([]);

    // key truthy + empty list: neither branch of the sync in the setter applies,
    // so the previously chosen instance is what stays on screen.
    act(() => { result.current.workspace.setActiveWorkspace('kiosk'); });
    expect(result.current.workspace.activeWorkspace).toBe('kiosk');
  });

  it('falls back to the default store when boot resolution answers an empty store', async () => {
    mocks.resolveBootStore.mockResolvedValue({ isBound: false, storeId: '', instanceId: null });
    const { result } = renderWorkspaceHook();
    await waitForLoaded(result);

    expect(result.current.workspace.resolvedStoreId).toBe('default');
    expect(mocks.listWorkspaces).toHaveBeenCalledWith('ticket-abc', 'default');
  });
});
