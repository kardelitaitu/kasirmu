// The terminals screen registers and deletes POS terminals and rewrites
// device bindings, so both its route and its nav entry must stay
// manager-gated: dropping `requiredRole` from either registration would
// expose the screen (or advertise it) to every signed-in role. The registry
// modules are the boundary; the registration shape is the behaviour.

import { describe, it, expect, vi } from 'vitest';

const { registerPage, registerNavItem } = vi.hoisted(() => ({
  registerPage: vi.fn(),
  registerNavItem: vi.fn(),
}));

vi.mock('@/registries/page-registry', () => ({ registerPage }));
vi.mock('@/registries/menu-registry', () => ({ registerNavItem }));
vi.mock('@/registries/icon', () => ({ icon: () => 'terminals-icon' }));

import { registerTerminalsFeature } from './register';

describe('registerTerminalsFeature', () => {
  it('registers the route and nav entry as manager-only', () => {
    registerTerminalsFeature();

    expect(registerPage).toHaveBeenCalledTimes(1);
    expect(registerPage).toHaveBeenCalledWith(
      expect.objectContaining({
        route: 'terminals',
        label: 'Terminals',
        requiredRole: 'manager',
      }),
    );
    // The page component is the lazy screen, not a placeholder.
    expect(registerPage.mock.calls[0]?.[0]?.component).toBeDefined();

    expect(registerNavItem).toHaveBeenCalledTimes(1);
    expect(registerNavItem).toHaveBeenCalledWith(
      expect.objectContaining({
        route: 'terminals',
        label: 'Terminals',
        requiredRole: 'manager',
        i18nKey: 'nav-terminals',
        section: 'tools',
        icon: 'terminals-icon',
      }),
    );
  });
});
