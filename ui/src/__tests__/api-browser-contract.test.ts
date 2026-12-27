// ── IPC contract tests for browser.ts ───────────────────────────
//
// Verifies the exported function calls loggedInvoke with the correct
// IPC command name and argument shape, and pins the dev-mock /
// plain-browser fallback contract (ADR #38): true when the backend
// accepted the request, false when the opener is unavailable.

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

// openExternalUrl's webview route is a DYNAMIC import of the opener plugin, so
// the mock has to exist before the first call. The factory reads openUrlMock
// only when the import resolves, which keeps it safe with a plain const.
const openUrlMock = vi.fn();
vi.mock('@tauri-apps/plugin-opener', () => ({
  openUrl: (...args: unknown[]) => openUrlMock(...args),
}));

import {
  dashboardActivationUrl,
  openDashboardActivation,
  openExternalUrl,
  openProductImagesOnTablet,
  openProductImagesScoped,
} from '@/api/browser';

describe('browser.ts IPC contract', () => {
  let openSpy: ReturnType<typeof vi.spyOn>;
  let warnSpy: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    mockInvoke.mockReset();
    openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('openProductImagesScoped → open_product_images_scoped with sessionToken + sku', async () => {
    mockInvoke.mockResolvedValue(undefined);
    const result = await openProductImagesScoped('tok_br', 'SKU-001');
    expect(mockInvoke).toHaveBeenCalledWith('open_product_images_scoped', {
      sessionToken: 'tok_br',
      sku: 'SKU-001',
    });
    expect(result).toBe(true);
  });

  it('does not touch window.open when the backend accepted the request', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await openProductImagesScoped('tok_br', 'SKU-001');
    expect(openSpy).not.toHaveBeenCalled();
    expect(warnSpy).not.toHaveBeenCalled();
  });

  it('sends only the sku — the search query is built server-side (ADR #38 D2/D3)', async () => {
    mockInvoke.mockResolvedValue(undefined);
    await openProductImagesScoped('tok_br', 'Arabica 1kg');
    const call = mockInvoke.mock.calls[0];
    expect(call?.[1]).toEqual({ sessionToken: 'tok_br', sku: 'Arabica 1kg' });
  });

  it('falls back to window.open and resolves false when the command is unavailable', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('command open_product_images_scoped not found'));
    const result = await openProductImagesScoped('tok_br', 'SKU-001');
    expect(result).toBe(false);
    expect(openSpy).toHaveBeenCalledWith(
      'https://www.google.com/search?tbm=isch&q=SKU-001',
      '_blank',
      'noopener,noreferrer',
    );
    expect(warnSpy).toHaveBeenCalledTimes(1);
  });

  it('URL-encodes the sku in the fallback link', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('unavailable'));
    await openProductImagesScoped('tok_br', 'Coffee Beans & more');
    expect(openSpy).toHaveBeenCalledWith(
      'https://www.google.com/search?tbm=isch&q=Coffee%20Beans%20%26%20more',
      '_blank',
      'noopener,noreferrer',
    );
  });

  it('never rejects — a failed IPC is absorbed by the fallback', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('boom'));
    await expect(openProductImagesScoped('tok_br', 'SKU-002')).resolves.toBe(false);
  });

  // The webview route had never run. 'openUrl' is what the tablet actually uses
  // — window.open is silently discarded there (wry 0.55.1 has no multi-window
  // support), which is exactly the divergence the fallback hides — so the two
  // branches must be told apart: plugin succeeded (no window.open at all) and
  // plugin refused (warn, then window.open).
  it('opens through the opener plugin inside a webview, never window.open', async () => {
    (window as unknown as { __TAURI_INTERNALS__?: { invoke: unknown } }).__TAURI_INTERNALS__ = {
      invoke: () => Promise.resolve(null),
    };
    openUrlMock.mockResolvedValue(undefined);
    try {
      await openExternalUrl('https://ozpos.my.id/en/pricing');
      expect(openUrlMock).toHaveBeenCalledWith('https://ozpos.my.id/en/pricing');
      expect(openSpy).not.toHaveBeenCalled();
    } finally {
      delete (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    }
  });

  it('falls back to window.open, with a warning, when the plugin refuses', async () => {
    (window as unknown as { __TAURI_INTERNALS__?: { invoke: unknown } }).__TAURI_INTERNALS__ = {
      invoke: () => Promise.resolve(null),
    };
    openUrlMock.mockRejectedValue(new Error('opener denied by scope'));
    try {
      await openExternalUrl('https://ozpos.my.id/en/pricing');
      expect(warnSpy).toHaveBeenCalledWith(
        'openUrl unavailable, falling back to window.open',
        expect.any(Error),
      );
      expect(openSpy).toHaveBeenCalledWith(
        'https://ozpos.my.id/en/pricing',
        '_blank',
        'noopener,noreferrer',
      );
    } finally {
      delete (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    }
  });

  it('routes the tablet product-image door and falls back on refusal', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(openProductImagesOnTablet('tok_br', 'SKU-003')).resolves.toBe(true);
    expect(mockInvoke).toHaveBeenLastCalledWith('open_product_images', {
      sessionToken: 'tok_br',
      sku: 'SKU-003',
    });

    mockInvoke.mockRejectedValueOnce(new Error('unregistered'));
    await expect(openProductImagesOnTablet('tok_br', 'SKU 4')).resolves.toBe(false);
    expect(warnSpy).toHaveBeenCalledWith(
      'open_product_images unavailable, using window.open fallback',
      expect.any(Error),
    );
    expect(openSpy).toHaveBeenCalledWith(
      'https://www.google.com/search?tbm=isch&q=SKU%204',
      '_blank',
      'noopener,noreferrer',
    );
  });

  it('builds the localized activation link and opens it', () => {
    expect(dashboardActivationUrl('id')).toBe('https://ozpos.my.id/id/login?next=/id/account');
    expect(dashboardActivationUrl(null)).toBe('https://ozpos.my.id/en/login?next=/en/account');
    // An unknown locale must never build /undefined/login.
    expect(dashboardActivationUrl('fr', 'id')).toBe(
      'https://ozpos.my.id/id/login?next=/id/account',
    );

    openDashboardActivation('id');
    expect(openSpy).toHaveBeenCalledWith(
      'https://ozpos.my.id/id/login?next=/id/account',
      '_blank',
      'noopener,noreferrer',
    );
  });
});
