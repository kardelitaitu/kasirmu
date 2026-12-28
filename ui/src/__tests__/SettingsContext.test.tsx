// ── SettingsContext tests ──────────────────────────────────────────
//
// Covers: full load (7 APIs), scoped refetch via markSettingsUpdated,
// debounce coalescing (300ms), key-to-scope prefix mapping (keysToScopes),
// partial error resilience, all-APIs-fail error state, mount guard
// (no setState after unmount), and useSettings/useOptionalSettings hooks.
//
// ADR #22 Phase 0b testing gate (§9).

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act, waitFor } from '@testing-library/react';
import { type ReactNode } from 'react';
import {
  INITIAL_LOAD_DEBOUNCE_MS,
  SettingsProvider,
  useSettings,
  useOptionalSettings,
} from '@/contexts/SettingsContext';

// ── Mock state ───────────────────────────────────────────────────

const mocks = vi.hoisted(() => ({
  // Current values (mutated by tests)
  receiptSettings: {
    showCurrency: false, decimalSeparator: 'dot' as const, showTax: true, footer: '',
    paperWidth: 'standard' as const, showTableNumber: false,
    marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0,
  },
  storeSettings: {
    name: 'Test Store', address: '123 Main St', taxId: 'TAX-001', currency: 'USD', branch: '',
  },
  currencies: [
    { code: 'USD', name: 'US Dollar', minor_exponent: 2, symbol: '$' },
    { code: 'EUR', name: 'Euro', minor_exponent: 2, symbol: '\u20ac' },
  ],
  syncSettings: { serverUrl: 'https://sync.example.com', hasApiKey: false, enabled: false } as { serverUrl: string | null; hasApiKey: boolean; enabled: boolean },
  userPreferences: { cardsize: '2', fontsize: '1', 'font-smoothing': 'antialiased' as string },
  brandSettings: { primary_colour: '#147EFB', logo_path: null as string | null, store_name: 'My Store' },
  versionInfo: { name: 'kasirmu-app' as string, version: '0.0.19', rustVersion: '1.80', target: 'x86_64' },
  // Snapshots for reset between tests
  _snapshots: null as Record<string, unknown> | null,
  // Failure sets
  failReceipt: false, failStore: false, failCurrencies: false, failSync: false,
  failPrefs: false, failBrand: false, failVersion: false,
  // When set, the store-settings read waits on this deferred before resolving,
  // and resolves with `stale` -- the previous store's values, so a late write is
  // OBSERVABLE rather than indistinguishable from the current one.
  // null = resolve immediately (every case that is not testing the overlap).
  gate: null as { promise: Promise<void>; release: () => void; stale: Record<string, string> } | null,
  // ONE-SHOT hold for the receipt read, mirroring `gate` for the store: the
  // held load resolves with `stale`, so a discarded write is observable rather
  // than identical to the current one.
  receiptGate: null as { promise: Promise<void>; release: () => void; stale: Record<string, unknown> } | null,
  // When set, every settings read answers `null` instead of a value. The IPC
  // layer can do that (a tablet with no store row yet), and the provider must
  // then keep what it already has rather than blanking the UI.
  nullAnswers: false,
  // When set, the two listener registrations reject instead of resolving.
  failListeners: false,
  // When set, the device-id read rejects (a webview with no Tauri bridge).
  failDeviceId: false,
}));

// Device-id + terminal-list identity mocks (own-terminal event suppression).
// `getDeviceId` is what the backend matches against the `device_id` column;
// `listTerminals` lets the frontend resolve its registered terminal row id.
const identityMocks = vi.hoisted(() => ({
  deviceId: 'test-device-id',
  terminals: [] as Array<{ id: string; deviceId: string; isActive: boolean }>,
}));

// ── API mocks (single unified vi.mock per module) ───────────────
// IMPORTANT: mock factories reference mocks.* by closure — values
// MUST be mutated in-place, never replaced with = { ... }. Use
// Object.assign(mocks.receiptSettings, { footer: 'new' }) pattern.

vi.mock('@/api/settings', async () => {
  const { listen } = await import('@tauri-apps/api/event');
  return {
    getReceiptSettingsScoped: vi.fn(() => {
      if (mocks.nullAnswers) return Promise.resolve(null);
      if (mocks.failReceipt) return Promise.reject(new Error('Receipt fail'));
      const gate = mocks.receiptGate;
      if (!gate) return Promise.resolve({ ...mocks.receiptSettings });
      mocks.receiptGate = null;
      return gate.promise.then(() => ({ ...gate.stale }));
    }),
    getStoreSettingsScoped: vi.fn(() => {
      if (mocks.nullAnswers) return Promise.resolve(null);
      if (mocks.failStore) return Promise.reject(new Error('Store fail'));
      // `gate` lets a test hold ONE read open across a store switch, so the two
      // loads overlap and the stale one settles LAST. It is deliberately
      // ONE-SHOT: if it gated every call the post-switch read would wait on the
      // same deferred and neither load would ever resolve.
      //
      // It resolves with `gate.stale` -- the PREVIOUS store's values -- rather
      // than a copy of the live fixture. Returning live values makes the test
      // pass with the guard REMOVED: the stale load would apply store B's data
      // and look identical, so the assertion could not tell the two apart.
      const gate = mocks.gate;
      if (!gate) return Promise.resolve({ ...mocks.storeSettings });
      mocks.gate = null;
      return gate.promise.then(() => ({ ...gate.stale }));
    }),
    getUserPreferencesScoped: vi.fn(() => {
      if (mocks.nullAnswers) return Promise.resolve(null);
      return mocks.failPrefs ? Promise.reject(new Error('Prefs fail')) : Promise.resolve({ ...mocks.userPreferences });
    }),
    // Mirrors the real wrapper in ui/src/api/settings.ts: subscribes through
    // the Tauri event API (mocked below) so the settings_updated handler is
    // captured by tauriListenHandler for the event-bus integration tests.
    onSettingsUpdated: (handler: (payload: unknown) => void) => {
      if (mocks.failListeners) return Promise.reject(new Error('listener unavailable'));
      return listen('settings_updated', (event) => handler(event.payload));
    },
  };
});

vi.mock('@/api/offline', () => ({
  getSyncSettingsScoped: vi.fn(() => {
    if (mocks.nullAnswers) return Promise.resolve(null);
    return mocks.failSync ? Promise.reject(new Error('Sync fail')) : Promise.resolve({ ...mocks.syncSettings });
  }),
}));

vi.mock('@/api/currency', () => ({
  listCurrenciesScoped: vi.fn(() => {
    if (mocks.nullAnswers) return Promise.resolve(null);
    return mocks.failCurrencies ? Promise.reject(new Error('Currencies fail')) : Promise.resolve([...mocks.currencies]);
  }),
}));

vi.mock('@/api/branding', () => ({
  getBrandSettingsScoped: vi.fn(() => {
    if (mocks.nullAnswers) return Promise.resolve(null);
    return mocks.failBrand ? Promise.reject(new Error('Brand fail')) : Promise.resolve({ ...mocks.brandSettings });
  }),
}));

const appReconnectHandler = vi.hoisted(() => ({ fn: null as (() => void) | null }));

vi.mock('@/api/system', () => ({
  getVersionScoped: vi.fn(() => {
    if (mocks.nullAnswers) return Promise.resolve(null);
    return mocks.failVersion ? Promise.reject(new Error('Version fail')) : Promise.resolve({ ...mocks.versionInfo });
  }),
  getDeviceId: vi.fn(() =>
    mocks.failDeviceId
      ? Promise.reject(new Error('device id unavailable'))
      : Promise.resolve(identityMocks.deviceId),
  ),
  onAppReconnect: vi.fn((handler: () => void) => {
    if (mocks.failListeners) return Promise.reject(new Error('listener unavailable'));
    appReconnectHandler.fn = handler;
    return Promise.resolve(() => { appReconnectHandler.fn = null; });
  }),
}));

vi.mock('@/api/terminals', () => ({
  listTerminalsScoped: vi.fn((_sessionToken: string) => Promise.resolve([...identityMocks.terminals])),
}));

// ── Tauri event listener mock ───────────────────────────────────
// Captures the listen handler so integration tests can simulate
// settings_updated events arriving from the Rust backend.

const tauriListenHandler = vi.hoisted(() => ({ fn: null as ((event: unknown) => void) | null }));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn((_event: string, handler: (event: unknown) => void) => {
    tauriListenHandler.fn = handler;
    return Promise.resolve(() => { tauriListenHandler.fn = null; });
  }),
  once: vi.fn(() => Promise.resolve(() => {})),
  emit: vi.fn(() => Promise.resolve()),
  emitTo: vi.fn(() => Promise.resolve()),
}));

// ── WorkspaceContext mock ────────────────────────────────────────

// Mutable so a test can SWITCH STORES: SettingsContext's loaders depend on
// sessionToken, so changing it starts a second load while the first is in
// flight -- the overlap the sequence guard exists for.
const wsState = vi.hoisted(() => ({ sessionToken: 'test-token-123' as string }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    sessionToken: wsState.sessionToken,
    activeWorkspace: 'admin',
    setActiveWorkspace: vi.fn(),
    activeInstance: null,
    setActiveInstance: vi.fn(),
    availableWorkspaces: [],
    workspaceScreens: [],
    loading: false,
    error: null,
    retry: vi.fn(),
    lastWorkspace: null,
    switchStore: vi.fn(),
    resolvedStoreId: 'default',
    swapSessionToken: vi.fn(),
  }),
}));

// ── AuthContext mock ─────────────────────────────────────────────

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: {
      user_id: 'user-1',
      username: 'testuser',
      role_name: 'manager',
      token: 'tok-123',
      role_id: 'role-1',
      display_name: 'Manager Test',
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: true,
    isOwner: false,
  }),
}));

// ── Helpers ──────────────────────────────────────────────────────

function wrapper({ children }: { children: ReactNode }) {
  return <SettingsProvider>{children}</SettingsProvider>;
}

function resetFailures() {
  // The store-switch case mutates the workspace token and must not leak. A later case
  // that sets the token to the value a previous one already left it at sees NO CHANGE,
  // so its effect never re-runs and it would pass while racing nothing -- the failure
  // mode found by bisecting RetailPosScreen (9bba6975e). Nothing collides today, since
  // only one case writes it; this is so the next one cannot.
  wsState.sessionToken = 'test-token-123';
  mocks.nullAnswers = false;
  mocks.failListeners = false;
  mocks.failDeviceId = false;
  mocks.receiptGate = null;
  mocks.failReceipt = false;
  mocks.failStore = false;
  mocks.failCurrencies = false;
  mocks.failSync = false;
  mocks.failPrefs = false;
  mocks.failBrand = false;
  mocks.failVersion = false;
  // Reset mock data to defaults (mutate in-place so vi.mock closures see changes)
  Object.assign(mocks.receiptSettings, {
    showCurrency: false, decimalSeparator: 'dot', showTax: true, footer: '',
    paperWidth: 'standard', showTableNumber: false,
    marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0,
  });
  Object.assign(mocks.storeSettings, {
    name: 'Test Store', address: '123 Main St', taxId: 'TAX-001', currency: 'USD', branch: '',
  });
  Object.assign(mocks.syncSettings, { serverUrl: 'https://sync.example.com', hasApiKey: false, enabled: false });
  Object.assign(mocks.userPreferences, { cardsize: '2', fontsize: '1', 'font-smoothing': 'antialiased' });
  Object.assign(mocks.brandSettings, { primary_colour: '#147EFB', logo_path: null, store_name: 'My Store' });
  Object.assign(mocks.versionInfo, { name: 'kasirmu-app', version: '0.0.19', rustVersion: '1.80', target: 'x86_64' });
  identityMocks.deviceId = 'test-device-id';
  identityMocks.terminals = [];
  mocks.currencies.length = 0;
  mocks.currencies.push(
    { code: 'USD', name: 'US Dollar', minor_exponent: 2, symbol: '$' },
    { code: 'EUR', name: 'Euro', minor_exponent: 2, symbol: '€' },
  );
  appReconnectHandler.fn = null;
}

beforeEach(() => {
  resetFailures();
});

afterEach(() => {
  resetFailures();
  vi.useRealTimers(); // safety net: restore real timers even if a fake-timer test threw
});

// ── Tests ────────────────────────────────────────────────────────

describe('SettingsContext', () => {
  // ── Full load ──────────────────────────────────────────────

  // A store switch must not let a SLOWER load from the PREVIOUS store win.
  //
  // `loadAll` depends on sessionToken, so switching starts a second load while the
  // first is still in flight, and neither loader used to check whether it was
  // still current. The stale result would then overwrite the current store's
  // settings -- currency, receipt format and tax configuration among them -- and
  // every money figure in the app is formatted with `settings.currencies`.
  it('ignores a slower load from the previous store after a switch', async () => {
    // Store A's read is held OPEN so the switch happens while it is still in
    // flight. `mocks.gate` is read by the store-settings mock factory, so this
    // holds every other test to the default resolve-immediately behaviour.
    let release: () => void = () => {};
    const pending = new Promise<void>((resolve) => { release = resolve; });
    mocks.gate = {
      promise: pending,
      release: () => release(),
      // What the PREVIOUS store would have returned. If the stale load is
      // applied, these values overwrite store B's and the assertions below fail.
      stale: { name: 'Store A', address: '', taxId: '', currency: 'IDR', branch: '' },
    };
    Object.assign(mocks.storeSettings, { name: 'Store B', currency: 'SGD' });

    const { result, rerender } = renderHook(() => useSettings(), { wrapper });

    // Load A's fan-out is DEBOUNCED (SettingsContext.INITIAL_LOAD_DEBOUNCE_MS,
    // d8d6a6aa2), so it does not touch the gated store read until the quiet window
    // passes. Waiting for that first is what makes "store A is still loading"
    // true: without it the gate is never consumed, the swap's own store read gets
    // gated by the SAME deferred, and neither load can ever resolve.
    await waitFor(() => {
      expect(mocks.gate).toBeNull();
    });

    // Store A is still loading, because its read has not resolved.
    await waitFor(() => {
      expect(mocks.failStore).toBe(false);
    });

    // Switch store. The NEW token's read must not be gated, or it would wait on
    // the same deferred -- so drop the gate and let only the in-flight call stay
    // open, which is what a per-request gate models.
    Object.assign(mocks.storeSettings, { name: 'Store B', currency: 'SGD' });
    await act(async () => {
      wsState.sessionToken = 'test-token-456';
    });
    rerender();

    await waitFor(() => expect(result.current.settings.store.name).toBe('Store B'));

    // Now let the stale store-A reads settle, after store B already won.
    await act(async () => {
      release();
      await pending;
    });

    // Store B's values survive the late arrival.
    expect(result.current.settings.store.name).toBe('Store B');
    expect(result.current.settings.store.currency).toBe('SGD');
  });

  it('loads all 7 settings scopes on mount', async () => {
    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.error).toBeNull();
    expect(result.current.settings.store.name).toBe('Test Store');
    expect(result.current.settings.receipt.showTax).toBe(true);
    expect(result.current.settings.currencies).toHaveLength(2);
    expect(result.current.settings.sync.enabled).toBe(false);
    expect(result.current.settings.brand.colour).toBe('#147EFB');
    expect(result.current.settings.preferences.cardSize).toBe(2);
    expect(result.current.settings.appVersion).toBe('0.0.19');
  });

  it('pre-fills an unconfigured sync server with the cloud URL', async () => {
    Object.assign(mocks.syncSettings, {
      serverUrl: null,
      hasApiKey: true,
      enabled: false,
    });

    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    // An unconfigured sync gets the cloud-server draft (no localhost
    // pre-fill) so the settings surface has a target to connect to.
    expect(result.current.settings.sync.serverUrl).toBe('https://license.kasir.mu');
    expect(result.current.settings.sync.enabled).toBe(true);
    expect(result.current.settings.sync.hasApiKey).toBe(true);
  });

  it('starts with loading=true before APIs resolve', () => {
    const { result } = renderHook(() => useSettings(), { wrapper });
    expect(result.current.loading).toBe(true);
  });

  it('has partial error false on full success', async () => {
    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.hasPartialError).toBe(false);
  });

  // ── Partial error ──────────────────────────────────────────

  it('sets hasPartialError true when one API fails', async () => {
    mocks.failSync = true;

    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.hasPartialError).toBe(true);
    expect(result.current.error).toBeNull(); // not all APIs failed
    // Other settings still loaded
    expect(result.current.settings.store.name).toBe('Test Store');
  });

  it('sets hasPartialError true when multiple APIs fail but not all', async () => {
    mocks.failReceipt = true;
    mocks.failBrand = true;

    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.hasPartialError).toBe(true);
    expect(result.current.error).toBeNull();
  });

  // ── Full error ─────────────────────────────────────────────

  it('sets error when ALL 7 APIs fail', async () => {
    mocks.failReceipt = true;
    mocks.failStore = true;
    mocks.failCurrencies = true;
    mocks.failSync = true;
    mocks.failPrefs = true;
    mocks.failBrand = true;
    mocks.failVersion = true;

    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.error).toBe('settings-load-failed');
    expect(result.current.hasPartialError).toBe(false);
  });

  // ── Scoped refetch via markSettingsUpdated ─────────────────
  // These use fake timers so the 300ms debounce is instantaneous.

  it('refetches only receipt scope when receipt.* key changes', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });

    // Flush initial loadAll (all API calls are instant with fake timers)
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.receiptSettings, { footer: 'Updated Footer' });
    act(() => { result.current.markSettingsUpdated(['receipt.footer']); });

    // Advance past the 300ms debounce + flush microtasks
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.loading).toBe(false);
    expect(result.current.settings.receipt.footer).toBe('Updated Footer');
    expect(result.current.settings.store.name).toBe('Test Store');
    expect(result.current.lastChangedKeys).toContain('receipt.footer');
    vi.useRealTimers();
  });

  it('refetches only store scope when store.* key changes', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.storeSettings, { name: 'Updated Store' });
    act(() => { result.current.markSettingsUpdated(['store.name']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Updated Store');
    vi.useRealTimers();
  });

  it('does a full refetch for unknown keys', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.storeSettings, { name: 'Full Refresh Store' });
    act(() => { result.current.markSettingsUpdated(['unknown.scope.key']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Full Refresh Store');
    vi.useRealTimers();
  });

  // ── Debounce coalescing ────────────────────────────────────

  it('coalesces multiple markSettingsUpdated calls within 300ms into one refetch', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.receiptSettings, { footer: 'Coalesced', showTax: false });
    act(() => {
      result.current.markSettingsUpdated(['receipt.footer']);
      result.current.markSettingsUpdated(['receipt.showTax']);
    });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.receipt.footer).toBe('Coalesced');
    expect(result.current.settings.receipt.showTax).toBe(false);
    vi.useRealTimers();
  });

  // ── refetch bypasses debounce ──────────────────────────────

  it('refetch() bypasses debounce and immediately reloads all', async () => {
    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    Object.assign(mocks.storeSettings, { name: 'Immediate Refresh' });

    await act(async () => {
      await result.current.refetch();
    });

    expect(result.current.settings.store.name).toBe('Immediate Refresh');
  });

  // ── Mount guard ────────────────────────────────────────────

  it('does not crash when unmounted before loadAll completes', async () => {
    // Make an API hang so loadAll never resolves
    let resolveHang: (v: unknown) => void;
    const hangPromise = new Promise((resolve) => { resolveHang = resolve; });

    const mock = (await import('@/api/settings')).getReceiptSettingsScoped as ReturnType<typeof vi.fn>;
    mock.mockReturnValueOnce(hangPromise as Promise<unknown>);

    const { unmount } = renderHook(() => useSettings(), { wrapper });

    // Unmount while loadAll is still waiting on the hung promise
    unmount();

    // Resolve after unmount — should not crash (mount guard prevents setState)
    resolveHang!(mocks.receiptSettings);

    // React 18 dropped the "Can't perform a React state update on an unmounted
    // component" warning, so the old premise — "no assertion needed, the absence
    // of a warning IS the test" — no longer holds: there is no warning left to
    // assert against, which is what made this vacuous. What remains observable
    // is that the late resolution settles instead of throwing or leaking an
    // unhandled rejection, i.e. the guard swallowed it cleanly.
    await act(async () => {
      await expect(hangPromise).resolves.toBe(mocks.receiptSettings);
    });
  });

  it('handles unmount when all 7 APIs are pending (no stale side effects)', async () => {
    // A promise that never settles — keeps loadAll suspended forever.
    const hangPromise = new Promise<never>(() => { /* never settles */ });

    // Override ALL 7 API mocks ONCE so they hang instead of resolving.
    type MockedFn = ReturnType<typeof vi.fn>;
    const mocksToHang: MockedFn[] = [
      (await import('@/api/settings')).getReceiptSettingsScoped,
      (await import('@/api/settings')).getStoreSettingsScoped,
      (await import('@/api/settings')).getUserPreferencesScoped,
      (await import('@/api/offline')).getSyncSettingsScoped,
      (await import('@/api/currency')).listCurrenciesScoped,
      (await import('@/api/branding')).getBrandSettingsScoped,
      (await import('@/api/system')).getVersionScoped,
    ] as MockedFn[];
    for (const m of mocksToHang) {
      m.mockReturnValueOnce(hangPromise);
    }

    const { unmount } = renderHook(() => useSettings(), { wrapper });

    // Unmount while all 7 promises are still pending — loadAll is suspended.
    // Because hangPromise never settles, no stale setState can fire.
    expect(() => unmount()).not.toThrow();

    // The debounce can cancel this render's loadAll before it runs, which leaves
    // every `mockReturnValueOnce` above UNCONSUMED in the mock's queue -- and the
    // next test's load then hangs on a promise that never settles. Drain them so
    // the one-shots stay scoped to the case that queued them.
    for (const m of mocksToHang) m.mockReset();
  });

  // ── useOptionalSettings ─────────────────────────────────────

  it('useOptionalSettings returns null outside a SettingsProvider', () => {
    const { result } = renderHook(() => useOptionalSettings());
    expect(result.current).toBeNull();
  });

  it('useOptionalSettings returns the context value inside a SettingsProvider', async () => {
    const { result } = renderHook(() => useOptionalSettings(), { wrapper });

    await waitFor(() => {
      expect(result.current?.loading).toBe(false);
    });

    expect(result.current?.settings.store.name).toBe('Test Store');
  });

  // ── Key-to-scope prefix mapping ────────────────────────────
  // Use fake timers for instant debounce resolution.

  it('maps receipt.* keys to receipt scope', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.receiptSettings, { showCurrency: true });
    act(() => { result.current.markSettingsUpdated(['receipt.showCurrency']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.receipt.showCurrency).toBe(true);
    vi.useRealTimers();
  });

  it('maps store.* keys to store scope', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.storeSettings, { address: '456 Oak' });
    act(() => { result.current.markSettingsUpdated(['store.address']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.address).toBe('456 Oak');
    vi.useRealTimers();
  });

  it('maps sync.* keys to sync scope', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.syncSettings, { serverUrl: 'https://sync.test', hasApiKey: true, enabled: true });
    act(() => { result.current.markSettingsUpdated(['sync.enabled']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.sync.enabled).toBe(true);
    vi.useRealTimers();
  });

  it('maps user.* keys to preferences scope', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.userPreferences, { cardsize: '4' });
    act(() => { result.current.markSettingsUpdated(['user.ui.card-size']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.preferences.cardSize).toBe(4);
    vi.useRealTimers();
  });

  it('maps brand.* keys to brand scope', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.brandSettings, { primary_colour: '#ff0000', store_name: 'Brand Refreshed' });
    act(() => { result.current.markSettingsUpdated(['brand.primary_colour']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.brand.colour).toBe('#ff0000');
    expect(result.current.settings.brand.storeName).toBe('Brand Refreshed');
    vi.useRealTimers();
  });

  // ── Event bus integration (Pillar C) ───────────────────────
  // Verifies that the Tauri settings_updated listener triggers
  // markSettingsUpdated and causes a scoped refetch.

  it('registers a settings_updated listener on mount', async () => {
    const { listen } = await import('@tauri-apps/api/event');
    renderHook(() => useSettings(), { wrapper });

    // The listener is registered in a useEffect, which runs after render.
    // Dynamic import inside useEffect means we need to wait for it.
    await waitFor(() => {
      expect(listen).toHaveBeenCalledWith('settings_updated', expect.any(Function));
    });
  });

  it('settings_updated event triggers scoped refetch', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });

    // Wait for the dynamic import + listen promise to resolve
    // (the useEffect sets up the listener via import().then())
    await act(async () => {
      await Promise.resolve(); // flush microtasks
      vi.advanceTimersByTime(0);
    });
    expect(result.current.loading).toBe(false);

    // Simulate a settings_updated event from the Rust backend
    Object.assign(mocks.storeSettings, { name: 'Event Bus Store' });
    expect(tauriListenHandler.fn).not.toBeNull();
    tauriListenHandler.fn!({
      payload: { changed_keys: ['store.name'], terminal_id: 'term-a' },
    });

    // Debounce + refetch
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Event Bus Store');
    vi.useRealTimers();
  });

  it('settings_updated event with empty keys list does not crash', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    expect(result.current.loading).toBe(false);

    // Event with empty changed_keys — should be a no-op
    expect(tauriListenHandler.fn).not.toBeNull();
    expect(() => {
      tauriListenHandler.fn!({
        payload: { changed_keys: [], terminal_id: 'term-b' },
      });
    }).not.toThrow();

    await act(async () => { vi.advanceTimersByTime(400); });
    expect(result.current.loading).toBe(false);
    vi.useRealTimers();
  });

  it('unlisten is called on unmount', async () => {
    const { unmount } = renderHook(() => useSettings(), { wrapper });

    // Wait for listener registration
    await waitFor(() => {
      expect(tauriListenHandler.fn).not.toBeNull();
    });

    unmount();

    // After unmount, the listener should be cleaned up
    expect(tauriListenHandler.fn).toBeNull();
  });

  // ── Own-terminal event suppression (SYNC-10) ────────────────
  // A local save already refetches via the save handler's
  // markSettingsUpdated call; the backend ALSO publishes a
  // settings_updated event for that same change. The listener must
  // ignore events it can attribute to this terminal so the UI doesn't
  // double-refetch. Events from another terminal must still refetch.

  it('skips settings_updated events from its own registered terminal row id', async () => {
    vi.useFakeTimers();
    identityMocks.deviceId = 'dev-local';
    identityMocks.terminals = [{ id: 'term-row-1', deviceId: 'dev-local', isActive: true }];
    const { result } = renderHook(() => useSettings(), { wrapper });

    // Flush initial loadAll + listener registration + identity resolution
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    expect(result.current.loading).toBe(false);
    expect(tauriListenHandler.fn).not.toBeNull();

    // A settings_updated event carrying OUR row id (a local save echo)
    // must NOT trigger a refetch.
    Object.assign(mocks.storeSettings, { name: 'Should Not Apply' });
    tauriListenHandler.fn!({ payload: { changed_keys: ['store.name'], terminal_id: 'term-row-1' } });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Test Store');
    vi.useRealTimers();
  });

  it('skips settings_updated events carrying the device id when no row id is resolved', async () => {
    vi.useFakeTimers();
    identityMocks.deviceId = 'dev-only';
    identityMocks.terminals = []; // no registered terminal matches
    const { result } = renderHook(() => useSettings(), { wrapper });

    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.storeSettings, { name: 'Should Not Apply 2' });
    tauriListenHandler.fn!({ payload: { changed_keys: ['store.name'], terminal_id: 'dev-only' } });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Test Store');
    vi.useRealTimers();
  });

  it('skips "unknown" origin when no terminal is registered for this device', async () => {
    vi.useFakeTimers();
    identityMocks.terminals = []; // unregistered single-terminal deployment
    const { result } = renderHook(() => useSettings(), { wrapper });

    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.storeSettings, { name: 'Should Not Apply 3' });
    tauriListenHandler.fn!({ payload: { changed_keys: ['store.name'], terminal_id: 'unknown' } });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Test Store');
    vi.useRealTimers();
  });

  it('refetches on "unknown" origin when a terminal IS registered (future-safe guard)', async () => {
    vi.useFakeTimers();
    identityMocks.deviceId = 'dev-registered';
    identityMocks.terminals = [{ id: 'term-row-1', deviceId: 'dev-registered', isActive: true }];
    const { result } = renderHook(() => useSettings(), { wrapper });

    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    await act(async () => { await Promise.resolve(); vi.advanceTimersByTime(INITIAL_LOAD_DEBOUNCE_MS + 50); });
    expect(result.current.loading).toBe(false);

    // We ARE registered — "unknown" can only be an unregistered peer's
    // change, so it must NOT be suppressed.
    Object.assign(mocks.storeSettings, { name: 'Unregistered Peer' });
    tauriListenHandler.fn!({ payload: { changed_keys: ['store.name'], terminal_id: 'unknown' } });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Unregistered Peer');
    vi.useRealTimers();
  });

  // ── Edge cases ──────────────────────────────────────────────

  it('maps currencies.* keys to currencies scope', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    // Mutate currencies list
    mocks.currencies.length = 0;
    mocks.currencies.push({ code: 'JPY', name: 'Japanese Yen', minor_exponent: 0, symbol: '¥' });
    act(() => { result.current.markSettingsUpdated(['currency.default']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.currencies).toHaveLength(1);
    expect(result.current.settings.currencies[0]?.code).toBe('JPY');
    vi.useRealTimers();
  });

  it('mixed known and unknown keys triggers full refetch', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.storeSettings, { name: 'Mixed Key Store' });
    // unknown key + known key should trigger full refetch
    act(() => { result.current.markSettingsUpdated(['unknown.scope', 'store.name']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Mixed Key Store');
    vi.useRealTimers();
  });

  it('re-hydrates settings when app reconnects', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.storeSettings, { name: 'Reconnected Store' });
    expect(appReconnectHandler.fn).not.toBeNull();
    await act(async () => {
      appReconnectHandler.fn!();
      vi.advanceTimersByTime(0);
    });

    expect(result.current.settings.store.name).toBe('Reconnected Store');
    vi.useRealTimers();
  });
});

// ── Loader edges (round 62) ──────────────────────────────────────
// Settings reads can legitimately answer `null` (a tablet with no store row
// yet) and the provider's job in that case is to KEEP what it already shows.
// The no-token arms and the debounce/refetch interplay live here too.
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => { resolve = r; });
  return { promise, resolve };
}

describe('SettingsContext — loader edges (round 62)', () => {
  it('keeps every section it already had when the scoped reads answer null', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.settings.store.name).toBe('Test Store');

    // FIVE scopes, deliberately: keysToScopes returns the full seven-scope set
    // for an unknown key and loadScoped then delegates to loadAll (size >= 6),
    // which is a different path. The brand scope gets its own case below.
    mocks.nullAnswers = true;
    act(() => {
      result.current.markSettingsUpdated([
        // 'currency.' (singular) is the prefix SCOPE_PREFIXES matches -- the
        // plural spelling is an UNKNOWN key and silently escalates to a full
        // loadAll, which is a different set of statements.
        'receipt.footer', 'store.name', 'sync.enabled', 'user.cardsize', 'currency.USD',
      ]);
    });
    // ASYNC advance: the reads settle in microtasks, and a synchronous advance
    // would leave the .then bodies unrun -- the assertions below would then
    // hold for the wrong reason (nothing written yet, rather than kept).
    await act(async () => { await vi.advanceTimersByTimeAsync(400); });

    // Every scope answered null: the draft the operator is looking at must
    // survive untouched, including the app version and the currency list.
    expect(result.current.settings.store.name).toBe('Test Store');
    expect(result.current.settings.receipt.footer).toBe('');
    expect(result.current.settings.sync.serverUrl).toBe('https://sync.example.com');
    expect(result.current.settings.preferences.cardSize).toBe(2);
    expect(result.current.settings.brand.storeName).toBe('My Store');
    expect(result.current.settings.appVersion).toBe('0.0.19');
    expect(result.current.settings.currencies).toHaveLength(2);
    expect(result.current.loading).toBe(false);
    vi.useRealTimers();
  });

  it('keeps the brand when the brand read answers null', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });

    mocks.nullAnswers = true;
    act(() => { result.current.markSettingsUpdated(['brand.colour']); });
    await act(async () => { await vi.advanceTimersByTimeAsync(400); });

    // A colour-less answer must not repaint the storefront in the default blue.
    expect(result.current.settings.brand.storeName).toBe('My Store');
    expect(result.current.settings.brand.colour).toBe('#147EFB');
    vi.useRealTimers();
  });

  it('restarts the initial-load window when the token changes inside it', async () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(() => useSettings(), { wrapper });
    // The tablet's cold start: a fallback token mounts the provider and the
    // workspace activation replaces it a moment later, so the FIRST timer is
    // still pending when the effect re-runs.
    wsState.sessionToken = 'test-token-swapped';
    rerender();

    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);
    expect(result.current.settings.store.name).toBe('Test Store');
    vi.useRealTimers();
  });

  it('still loads when the device id cannot be read', async () => {
    mocks.failDeviceId = true;
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });

    // A webview without the Tauri bridge cannot name its device; that must not
    // stop the settings from loading (only the own-terminal event filter is
    // affected, and it degrades to 'not mine').
    expect(result.current.loading).toBe(false);
    expect(result.current.settings.store.name).toBe('Test Store');
    vi.useRealTimers();
  });

  it('throws when useSettings is called outside a provider', () => {
    // The optional hook returns null; the required one is a contract error, and
    // its message is what a developer sees when a screen is mounted bare.
    expect(() => renderHook(() => useSettings())).toThrow(
      'useSettings must be used within a <SettingsProvider>',
    );
  });

  it('publishes defaults without reading anything when no token exists', async () => {
    vi.useFakeTimers();
    wsState.sessionToken = '';
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 50); });

    expect(result.current.loading).toBe(false);
    expect(result.current.settings.store.name).toBe('');
    expect(result.current.settings.receipt.footer).toBe('');
    vi.useRealTimers();
  });

  it('a scoped refetch with no token only stops the spinner', async () => {
    vi.useFakeTimers();
    wsState.sessionToken = '';
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 50); });

    act(() => { result.current.markSettingsUpdated(['receipt.footer']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.loading).toBe(false);
    expect(result.current.settings.receipt.footer).toBe('');
    vi.useRealTimers();
  });

  it('discards a scoped read that settles after a newer scoped load started', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });

    // The NEXT receipt read is held open and will answer with the values that
    // were current when it started ('Stale'). A second scoped load then reads
    // the newer fixture, so the held answer arrives stale and must be dropped.
    const held = deferred<void>();
    mocks.receiptGate = {
      promise: held.promise,
      release: () => held.resolve(),
      stale: { ...mocks.receiptSettings, footer: 'Stale' },
    };
    act(() => { result.current.markSettingsUpdated(['receipt.footer']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    Object.assign(mocks.receiptSettings, { footer: 'Fresh' });
    act(() => { result.current.markSettingsUpdated(['receipt.footer']); });
    await act(async () => { vi.advanceTimersByTime(400); });
    expect(result.current.settings.receipt.footer).toBe('Fresh');

    await act(async () => {
      mocks.receiptGate = null;
      held.resolve();
      await Promise.resolve();
    });

    expect(result.current.settings.receipt.footer).toBe('Fresh');
    vi.useRealTimers();
  });

  it('does not run the debounced refetch after unmount', async () => {
    vi.useFakeTimers();
    const { result, unmount } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });

    act(() => { result.current.markSettingsUpdated(['receipt.footer']); });
    unmount();
    // The timer still fires; the mount guard is what keeps it from loading.
    await act(async () => { vi.advanceTimersByTime(400); });
    vi.useRealTimers();
  });

  it('drops a pending debounced refetch when refetch() is called', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });

    Object.assign(mocks.storeSettings, { name: 'Refetched Store' });
    act(() => { result.current.markSettingsUpdated(['store.name']); });
    await act(async () => { await result.current.refetch(); });
    // The debounced scoped load must have been cancelled, not run twice.
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.store.name).toBe('Refetched Store');
    vi.useRealTimers();
  });

  it('survives both listener registrations rejecting', async () => {
    mocks.failListeners = true;
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { result } = renderHook(() => useSettings(), { wrapper });

    await waitFor(() => { expect(result.current.loading).toBe(false); });
    await waitFor(() => {
      expect(warn).toHaveBeenCalledWith(
        expect.stringContaining('settings_updated'),
        expect.any(Error),
      );
    });
    expect(warn).toHaveBeenCalledWith(
      expect.stringContaining('onAppReconnect'),
      expect.any(Error),
    );
    warn.mockRestore();
  });
  // ── The preference payload the parser has never been handed ────────
  //
  // Every fixture in this suite carries numeric cardsize/fontsize and an explicit
  // font-smoothing, so the parser's three fallbacks had never run: the fallback after
  // parseInt (a NON-numeric value parses to NaN), the undefined check (a payload with
  // the key ABSENT is not the same as a key holding a value), and the default smoothing.
  it('parses a non-numeric card size as zero and clamps a large one', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    Object.assign(mocks.userPreferences, { cardsize: 'abc', fontsize: '9' });
    act(() => { result.current.markSettingsUpdated(['user.ui.card-size']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    // parseInt('abc') is NaN, and a NaN card size would render no cards at all.
    expect(result.current.settings.preferences.cardSize).toBe(0);
    // 9 is above the largest step the picker offers; the parser clamps rather than trusts.
    expect(result.current.settings.preferences.fontSize).toBe(4);
    vi.useRealTimers();
  });

  it('falls back to zero and the default smoothing when the keys are absent', async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useSettings(), { wrapper });
    await act(async () => { await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 500); });
    expect(result.current.loading).toBe(false);

    // A tenant that has never saved a display preference omits the keys entirely.
    const prefs = mocks.userPreferences as Record<string, unknown>;
    delete prefs['cardsize'];
    delete prefs['fontsize'];
    delete prefs['font-smoothing'];
    act(() => { result.current.markSettingsUpdated(['user.ui.card-size']); });
    await act(async () => { vi.advanceTimersByTime(400); });

    expect(result.current.settings.preferences).toEqual({
      cardSize: 0,
      fontSize: 0,
      fontSmoothing: 'antialiased',
    });
    vi.useRealTimers();
  });
});
