// ── AppLayout — the sidebar overlay, accordion and shell chrome ─────
//
// Why this file exists: AppLayout is mounted by every desktop screen through
// AppShell, and the AppShell suites are about ROUTES. They never click the
// sidebar collapse button, never expand a section and never press Escape with
// the overlay open, so the collapse persistence, the capture-phase Escape
// handler (the one that races AppShell's workspace handler) and the section
// accordion had no case of their own.
//
// The leaf chrome (banners, switchers, status bar, role badge) is replaced with
// probes: each one calls IPC on mount in production and none of them is this
// file's subject. Tooltip is reduced to its children so nothing depends on
// hover timers.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, screen, fireEvent } from '@testing-library/react';
import AppLayout, { isSidebarOverlayPresented } from '@/app/AppLayout';
import { clearNavItems, registerNavItem } from '@/registries/menu-registry';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import sharedFtl from '@/locales/shared.ftl?raw';

const brandBox = vi.hoisted(() => ({
  settings: { store_name: 'Warung Annisa', logo_path: null as string | null },
}));

vi.mock('@/contexts/BrandContext', async (importOriginal) => {
  const actual = await importOriginal<{
    BrandProvider: React.ComponentType<{ children: React.ReactNode }>;
  }>();
  return { ...actual, useBrand: () => ({ settings: brandBox.settings }) };
});

vi.mock('@/app/Tooltip', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('@/app/UpdateBanner', () => ({ default: () => null }));
vi.mock('@/app/StorageBanner', () => ({ default: () => null }));
vi.mock('@/app/StatusBar', () => ({ default: () => null }));
vi.mock('@/features/memo/MemoBanner', () => ({ default: () => null }));
vi.mock('@/components/RoleBadge', () => ({ default: () => null }));
vi.mock('@/components/StoreSwitcher', () => ({ default: () => null }));
vi.mock('@/components/OrgSwitcher', () => ({ default: () => null }));
vi.mock('@/components/StockAlertBell', () => ({
  default: ({ onClick }: { sessionToken: string; onClick?: () => void }) => (
    <button type="button" data-testid="stock-bell" onClick={onClick}>bell</button>
  ),
}));

const COLLAPSE_KEY = 'app-sidebar-collapsed';

// Dual-shape storage spy (see topologyExport.test.ts): test-setup.ts
// installs a plain-object memory store whose methods are own properties,
// so a Storage.prototype spy is never called there; on a real jsdom
// Storage instance an own-property spy is silently ignored instead.
// Spy both shapes and count refusals in the implementation itself.
function spyStorage<M extends 'getItem' | 'setItem' | 'removeItem'>(
  method: M,
  impl: Storage[M],
) {
  let calls = 0;
  const counting = ((...args: unknown[]) => {
    calls += 1;
    return (impl as (...a: unknown[]) => unknown)(...args);
  }) as Storage[M];
  const protoSpy =
    typeof Storage !== 'undefined' && localStorage instanceof Storage
      ? vi.spyOn(Storage.prototype, method).mockImplementation(counting as never)
      : null;
  const instanceSpy = vi.spyOn(localStorage, method).mockImplementation(counting as never);
  return {
    get calls() { return calls; },
    mockRestore: () => {
      instanceSpy.mockRestore();
      protoSpy?.mockRestore();
    },
  };
}

const EXPANDED_KEY = 'app-sidebar-expanded';
const LEGACY_KEY = 'app-sidebar-sections';

function aside(): HTMLElement {
  const el = document.querySelector('.app-sidebar');
  if (!(el instanceof HTMLElement)) throw new Error('sidebar not mounted');
  return el;
}

function scrim(): HTMLElement | null {
  const el = document.querySelector('.app-sidebar-scrim');
  return el instanceof HTMLElement ? el : null;
}

function sectionHeader(label: string): HTMLElement {
  const headers = Array.from(document.querySelectorAll('.app-sidebar-section-header'));
  const found = headers.find((h) => h.textContent?.includes(label));
  if (!(found instanceof HTMLElement)) throw new Error('section header not found: ' + label);
  return found;
}

function sidebarButton(className: string): HTMLElement {
  // Both the aside collapse button and the topbar toggle carry the same
  // accessible name ('Collapse sidebar' / 'Expand sidebar'), so the label is
  // ambiguous on purpose in production and the class is the address.
  const el = document.querySelector('.' + className);
  if (!(el instanceof HTMLElement)) throw new Error('sidebar button not found: ' + className);
  return el;
}

function escapeEvent(init: KeyboardEventInit = {}): KeyboardEvent {
  return new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true, ...init });
}

async function mount(route = 'pos', sessionToken: string | null = 'tok') {
  const onNavigate = vi.fn();
  const view = await renderWithProviders(
    <AppLayout route={route} onNavigate={onNavigate} sessionToken={sessionToken}>
      <div data-testid="page-content">page</div>
    </AppLayout>,
    sharedFtl,
  );
  return { onNavigate, view };
}

beforeEach(() => {
  localStorage.clear();
  clearNavItems();
  registerNavItem({ route: 'pos', label: 'Pos', section: 'sales' });
  registerNavItem({ route: 'settings', label: 'Settings', section: 'settings' });
  brandBox.settings = { store_name: 'Warung Annisa', logo_path: null };
  document.title = 'kasir.mu';
});

afterEach(() => {
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});

describe('AppLayout — the sidebar overlay', () => {
  it('starts expanded, persists the collapse through the sidebar button', async () => {
    await mount();
    expect(aside().className).not.toContain('collapsed');
    expect(scrim()).not.toBeNull();

    await fireEvent.click(sidebarButton('sidebar-collapse-btn'));

    expect(aside().className).toContain('collapsed');
    expect(scrim()).toBeNull();
    expect(localStorage.getItem(COLLAPSE_KEY)).toBe('true');
  });

  it('reads a persisted collapse at mount and expands again on demand', async () => {
    localStorage.setItem(COLLAPSE_KEY, 'true');
    await mount();

    expect(aside().className).toContain('collapsed');
    expect(scrim()).toBeNull();

    await fireEvent.click(sidebarButton('sidebar-toggle'));

    expect(aside().className).not.toContain('collapsed');
    expect(scrim()).not.toBeNull();
    expect(localStorage.getItem(COLLAPSE_KEY)).toBe('false');
  });

  it('dismisses the overlay when its scrim is clicked', async () => {
    await mount();

    await fireEvent.click(scrim()!);

    expect(aside().className).toContain('collapsed');
    expect(localStorage.getItem(COLLAPSE_KEY)).toBe('true');
  });

  it('closes the overlay on Escape and consumes the key', async () => {
    await mount();
    const event = escapeEvent();

    // Dispatch inside act: the handler sets React state, and a raw
    // document.dispatchEvent outside act leaves the commit queued.
    await act(async () => {
      document.dispatchEvent(event);
    });

    expect(aside().className).toContain('collapsed');
    expect(event.defaultPrevented).toBe(true);
  });

  it('leaves Escape to a dialog that sits above the sidebar', async () => {
    await mount();
    const dialog = document.createElement('div');
    dialog.setAttribute('aria-modal', 'true');
    document.body.appendChild(dialog);
    const event = escapeEvent();

    document.dispatchEvent(event);

    expect(aside().className).not.toContain('collapsed');
    expect(event.defaultPrevented).toBe(false);
    dialog.remove();
  });

  it('leaves the emergency chord to the workspace handler', async () => {
    await mount();
    const event = escapeEvent({ metaKey: true, shiftKey: true });

    document.dispatchEvent(event);

    expect(aside().className).not.toContain('collapsed');
    expect(event.defaultPrevented).toBe(false);
  });

  it('leaves an Escape another listener already handled', async () => {
    await mount();
    const event = escapeEvent();
    event.preventDefault();

    document.dispatchEvent(event);

    expect(aside().className).not.toContain('collapsed');
  });

  it('installs no Escape handler while the sidebar is collapsed', async () => {
    localStorage.setItem(COLLAPSE_KEY, 'true');
    await mount();
    const event = escapeEvent();

    document.dispatchEvent(event);

    // Nothing to close: the key travels on untouched for the workspace handler.
    expect(event.defaultPrevented).toBe(false);
    expect(scrim()).toBeNull();
  });
});

describe('isSidebarOverlayPresented', () => {
  it('is false with no scrim in the document', () => {
    expect(isSidebarOverlayPresented()).toBe(false);
  });

  it('is false when the cascade keeps the scrim unpainted', () => {
    const el = document.createElement('div');
    el.className = 'app-sidebar-scrim';
    el.style.display = 'none';
    document.body.appendChild(el);

    expect(isSidebarOverlayPresented()).toBe(false);
  });

  it('is true when the scrim actually paints', async () => {
    await mount();

    expect(isSidebarOverlayPresented()).toBe(true);
  });
});

describe('AppLayout — the section accordion', () => {
  it('opens one section at a time and persists the choice', async () => {
    await mount();
    expect(screen.queryByRole('button', { name: 'Pos' })).toBeNull();

    await fireEvent.click(sectionHeader('Sales'));

    expect(sectionHeader('Sales').getAttribute('aria-expanded')).toBe('true');
    expect(screen.getByRole('button', { name: 'Pos' })).toBeTruthy();
    expect(localStorage.getItem(EXPANDED_KEY)).toBe('sales');

    await fireEvent.click(sectionHeader('Settings'));

    expect(sectionHeader('Sales').getAttribute('aria-expanded')).toBe('false');
    expect(sectionHeader('Settings').getAttribute('aria-expanded')).toBe('true');
    expect(localStorage.getItem(EXPANDED_KEY)).toBe('settings');

    await fireEvent.click(sectionHeader('Settings'));

    expect(sectionHeader('Settings').getAttribute('aria-expanded')).toBe('false');
    expect(localStorage.getItem(EXPANDED_KEY)).toBeNull();
  });

  it('restores an expanded section from the previous visit', async () => {
    localStorage.setItem(EXPANDED_KEY, 'settings');
    await mount();

    expect(sectionHeader('Settings').getAttribute('aria-expanded')).toBe('true');
    // The section header also reads 'Settings', so address the nav row by class.
    const items = Array.from(document.querySelectorAll('.app-nav-item'));
    expect(items.map((el) => el.textContent)).toEqual(['Settings']);
  });

  it('drops the legacy multi-section key on mount', async () => {
    localStorage.setItem(LEGACY_KEY, '{"sales":true,"settings":false}');
    await mount();

    expect(localStorage.getItem(LEGACY_KEY)).toBeNull();
    expect(sectionHeader('Sales').getAttribute('aria-expanded')).toBe('false');
  });

  it('survives a storage that refuses to be read', async () => {
    const getItem = spyStorage('getItem', (key: string) => {
      if (key === LEGACY_KEY || key === EXPANDED_KEY) throw new Error('storage unavailable');
      return null;
    });

    await mount();

    expect(getItem.calls).toBeGreaterThanOrEqual(1);
    expect(sectionHeader('Sales').getAttribute('aria-expanded')).toBe('false');
  });
});

describe('AppLayout — shell chrome', () => {
  it('hides the top bar on admin routes only', async () => {
    const first = await mount('pos');
    expect(document.querySelector('.app-topbar')).not.toBeNull();
    first.view.unmount();

    await mount('settings');
    expect(document.querySelector('.app-topbar')).toBeNull();
  });

  it('routes the stock-alert bell to products, and hides it without a session', async () => {
    const { onNavigate, view } = await mount('pos', 'tok');

    await fireEvent.click(screen.getByTestId('stock-bell'));
    expect(onNavigate).toHaveBeenCalledWith('products');

    view.unmount();
    await mount('pos', null);
    expect(screen.queryByTestId('stock-bell')).toBeNull();
  });

  it('titles the document after the brand and swaps in the logo', async () => {
    await mount();
    expect(document.title).toBe('Warung Annisa — kasir.mu');
    expect(document.querySelector('.app-sidebar-brand-icon')).not.toBeNull();

    document.body.innerHTML = '';
    brandBox.settings = { store_name: '', logo_path: '/tmp/logo.png' };
    await mount();

    expect(document.title).toBe('kasir.mu');
    const logo = document.querySelector('.app-sidebar-logo-img');
    expect(logo?.getAttribute('src')).toBe('file:///tmp/logo.png');
  });

  it('marks the active route and navigates from a nav item', async () => {
    const { onNavigate } = await mount('pos');
    await fireEvent.click(sectionHeader('Sales'));

    const item = screen.getByRole('button', { name: 'Pos' });
    expect(item.getAttribute('aria-current')).toBe('page');
    await fireEvent.click(item);

    expect(onNavigate).toHaveBeenCalledWith('pos');
  });
});
