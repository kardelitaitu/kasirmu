/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// ── Behaviour tests for settings.ts ────────────────────────────
//
// Specta settings slice (2026-12-26): wire shape for the settings
// commands is generated from Rust and pinned by the
// verify-ipc-bindings drift gate. What remains is wrapper behaviour:
// the null-token guards reject before invoking, scoped reads forward
// session+key, void wrappers resolve undefined, errors propagate.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const { mockInvoke, mockListen } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
  mockListen: vi.fn(),
}));
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: mockListen }));

import {
  getReceiptSettingsScoped,
  setStoreSettingsScoped,
  getSettingScoped,
  setSettingScoped,
  setSettingsScoped,
  setCreditSettingsScoped,
  settleCreditScoped,
  seedDefaultRolesScoped,
  onSettingsUpdated,
} from '@/api/settings';

describe('settings.ts wrapper behaviour', () => {
  const TOKEN = 'tok_settings';

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('null session token rejects without invoking', async () => {
    await expect(getSettingScoped(null, 'k')).rejects.toThrow('No session token');
    await expect(setSettingScoped(null, 'k', 'v')).rejects.toThrow('No session token');
    await expect(setSettingsScoped(null, { k: 'v' })).rejects.toThrow('No session token');
    expect(mockInvoke).not.toHaveBeenCalled();
  });

  it('scoped get forwards session token and key', async () => {
    mockInvoke.mockResolvedValue('v');
    await expect(getSettingScoped(TOKEN, 'store.name')).resolves.toBe('v');
    expect(mockInvoke).toHaveBeenCalledWith('get_setting_scoped', {
      sessionToken: TOKEN,
      key: 'store.name',
    });
  });

  it('void wrappers resolve undefined, not the generated null', async () => {
    mockInvoke.mockResolvedValue(null);
    const args = { name: 'My Store', address: '456 New', taxId: '456', currency: 'IDR', branch: 'New', logo: '' };
    await expect(setStoreSettingsScoped(TOKEN, args)).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('set_store_settings_scoped', { sessionToken: TOKEN, args });
  });

  it('propagates errors', async () => {
    mockInvoke.mockRejectedValue(new Error('settings error'));
    await expect(getReceiptSettingsScoped(TOKEN)).rejects.toThrow('settings error');
  });

  // ── Credit, seeding and bulk writes ─────────────────────────
  //
  // The credit (tab) doors are reached from the tab-settlement screen; the seed
  // door runs once during first-run role setup. Both are void wrappers whose
  // generated command answers null, so a wrapper that forgot to normalise it
  // would leak null into a Promise<void>.

  it('setCreditSettingsScoped writes the credit settings and resolves to void', async () => {
    const args = { enabled: true, maxCreditMinor: 500000 } as unknown as Parameters<typeof setCreditSettingsScoped>[1];
    mockInvoke.mockResolvedValue(null);
    await expect(setCreditSettingsScoped(TOKEN, args)).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('set_credit_settings_scoped', {
      sessionToken: TOKEN,
      args,
    });
  });

  it('settleCreditScoped settles one credit sale by id', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(settleCreditScoped(TOKEN, 'sale-7')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('settle_credit_scoped', {
      sessionToken: TOKEN,
      saleId: 'sale-7',
    });
  });

  it('seedDefaultRolesScoped returns the number of roles the backend created', async () => {
    mockInvoke.mockResolvedValue(5);
    await expect(seedDefaultRolesScoped(TOKEN)).resolves.toBe(5);
    expect(mockInvoke).toHaveBeenCalledWith('seed_default_roles_scoped', {
      sessionToken: TOKEN,
    });
  });

  it('setSettingsScoped writes the whole entry map and resolves to void', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(setSettingsScoped(TOKEN, { 'store.name': 'Budi', 'store.tax': '11' })).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('set_settings_scoped', {
      sessionToken: TOKEN,
      entries: { 'store.name': 'Budi', 'store.tax': '11' },
    });
  });

  // ── Settings broadcast ──────────────────────────────────────
  //
  // SettingsContext registers this on mount so a change made on another terminal
  // repaints this one. Outside a Tauri webview the event module is absent, and
  // the subscription must degrade to a silent no-op rather than reject during mount.

  it('onSettingsUpdated subscribes to settings_updated and forwards the payload', async () => {
    const unlisten = vi.fn();
    mockListen.mockResolvedValue(unlisten);
    const handler = vi.fn();

    const release = await onSettingsUpdated(handler);
    expect(mockListen).toHaveBeenCalledWith('settings_updated', expect.any(Function));

    const cb = mockListen.mock.calls[0]![1] as unknown as (event: {
      payload: { changed_keys: string[]; terminal_id: string };
    }) => void;
    cb({ payload: { changed_keys: ['store.name'], terminal_id: 'term-1' } });
    expect(handler).toHaveBeenCalledWith({ changed_keys: ['store.name'], terminal_id: 'term-1' });
    expect(release).toBe(unlisten);
  });

  it('surfaces a listen() rejection to the caller instead of swallowing it', async () => {
    // The wrapper deliberately returns the listen promise UNAWAITED so the failure
    // still reaches the caller for logging; only a failed module IMPORT takes the
    // no-op branch. Pinning it keeps a future "helpful" await from silently
    // turning a broken subscription into a quiet success.
    mockListen.mockRejectedValueOnce(new Error('event api unavailable'));
    await expect(onSettingsUpdated(() => {})).rejects.toThrow('event api unavailable');
  });

  // Ceiling, measured: the catch arm that returns the no-op unlisten
  // (settings.ts:334-336) cannot be reached from a test. It fires only when
  // import('@tauri-apps/api/event') rejects, but generated/tablet.ts imports that
  // same module STATICALLY at tablet.ts:19, so a world where the import fails is a
  // world where this module never loaded at all. Forcing it with a throwing
  // module factory fails the generated bindings import first (verified: "There was
  // an error when mocking a module ... tablet.ts:19:1").
});
