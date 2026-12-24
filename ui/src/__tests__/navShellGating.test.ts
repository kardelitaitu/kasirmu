/**
 * A withdrawn screen must not be ADVERTISED. Round 101 removed the in-screen
 * doors to the screens a tablet withdraws (Vendor Bills, Topology), but both
 * still registered a nav item, so the tablet sidebar listed a destination that
 * opens a notice. The menu registry had no shell capability at all — a nav
 * item could not say which shells it belongs to — which is the follow-up that
 * entry left open.
 */
import { beforeAll, describe, expect, it, vi } from 'vitest';

const shell = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  getShellKind: () => (shell.tablet ? 'tablet' : 'desktop'),
  setShellKind: vi.fn(),
}));

import { registerAllFeatures } from '@/features';
import { getNavItems } from '@/registries/menu-registry';

beforeAll(() => {
  registerAllFeatures();
});

/** Routes the sidebar would offer an owner on the current shell. */
function navRoutes(): string[] {
  return getNavItems(undefined, 'owner').map((item) => item.route);
}

describe('a nav item may be limited to one shell', () => {
  it('offers the desktop-only screens on the desktop', () => {
    shell.tablet = false;
    expect(navRoutes()).toContain('vendor-bills');
    expect(navRoutes()).toContain('topology');
  });

  it('withholds them on the tablet, where their screens withdraw', () => {
    shell.tablet = true;
    expect(navRoutes()).not.toContain('vendor-bills');
    expect(navRoutes()).not.toContain('topology');
  });

  it('keeps the screens both shells can actually run', () => {
    shell.tablet = true;
    const routes = navRoutes();
    for (const route of ['sales', 'purchase-orders', 'locations', 'products', 'settings']) {
      expect(routes).toContain(route);
    }
  });
});