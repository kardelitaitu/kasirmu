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

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  getReceiptSettingsScoped,
  setStoreSettingsScoped,
  getSettingScoped,
  setSettingScoped,
  setSettingsScoped,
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
});
