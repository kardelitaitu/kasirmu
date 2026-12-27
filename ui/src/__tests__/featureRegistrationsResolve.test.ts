/**
 * Every feature's register.tsx, resolved.
 *
 * Each feature module registers its screens lazily:
 *   const X = lazy(() => import('./X'));
 * Those arrows are the ONLY code that turns a registered route into a module,
 * and until this file nothing executed one - a screen suite imports the screen
 * DIRECTLY, so a wrong path, a renamed file or a broken default export in a
 * register.tsx could only be discovered by a user opening that route.
 *
 * The suite imports every register module, calls its register function, and then
 * RESOLVES each page's lazy chunk (React's lazy payload exposes the constructor;
 * calling it starts the real dynamic import). It also pins the registry fact a
 * duplicate route would quietly overwrite: registerPage is last-write-wins.
 */
import { describe, it, expect, beforeEach } from 'vitest';
import { clearPages, getAllPages } from '@/registries/page-registry';

type LazyLike = {
  $$typeof: symbol;
  _payload: { _status: number; _result: unknown };
  _init: (payload: unknown) => unknown;
};

// Relative to THIS file (ui/src/__tests__), so the feature tree is one level up.
const REGISTERS = import.meta.glob<Record<string, unknown>>('../features/*/register.tsx');

function registerFns(mod: Record<string, unknown>): Array<() => void> {
  return Object.entries(mod)
    .filter(([name, value]) => name.startsWith('register') && typeof value === 'function')
    .map(([, value]) => value as () => void);
}

/**
 * Starts a React.lazy chunk and returns what the dynamic import resolved to.
 * React's _init throws the pending thenable on first call, so the throw is
 * expected; the payload's _result is the promise the import returned.
 */
async function resolveLazy(component: unknown): Promise<Record<string, unknown> | null> {
  const lazy = component as Partial<LazyLike>;
  if (typeof lazy._init !== 'function' || !lazy._payload) return null;
  try {
    lazy._init(lazy._payload);
  } catch {
    // React rethrows the pending import; the payload still carries it.
  }
  const pending = lazy._payload._result;
  const value = typeof pending === 'function' ? (pending as () => unknown)() : pending;
  return (await value) as Record<string, unknown>;
}

describe('every feature register.tsx resolves its lazy screens', () => {
  beforeEach(() => {
    clearPages();
  });

  it('registers at least one page per feature module, with a route and a label', async () => {
    const paths = Object.keys(REGISTERS).sort();
    expect(paths.length, 'every feature register file is discovered').toBeGreaterThanOrEqual(20);
    for (const path of paths) {
      const mod = (await REGISTERS[path]!()) as Record<string, unknown>;
      const fns = registerFns(mod);
      expect(fns.length, path + ' exports a register function').toBeGreaterThan(0);
      const before = getAllPages().length;
      for (const fn of fns) fn();
      const added = getAllPages().slice(before);
      expect(added.length, path + ' registered something').toBeGreaterThan(0);
      for (const page of added) {
        expect(page.route, path + ' route is non-empty').toBeTruthy();
        expect(page.label, path + ' ' + page.route + ' has a label').toBeTruthy();
        expect(page.component, path + ' ' + page.route + ' has a component').toBeTruthy();
      }
    }
  });

  it('resolves every registered lazy chunk and finds a renderable default export', async () => {
    for (const path of Object.keys(REGISTERS)) {
      const mod = (await REGISTERS[path]!()) as Record<string, unknown>;
      for (const fn of registerFns(mod)) fn();
    }
    const pages = getAllPages();
    expect(pages.length).toBeGreaterThan(20);
    const unresolved: string[] = [];
    for (const page of pages) {
      const loaded = await resolveLazy(page.component);
      if (loaded === null) {
        const kind = typeof page.component;
        expect(
          kind === 'function' || kind === 'object',
          page.route + ' registers a renderable component',
        ).toBe(true);
        continue;
      }
      const exported = loaded['default'];
      if (typeof exported !== 'function' && typeof exported !== 'object') {
        unresolved.push(page.route);
      }
    }
    expect(unresolved, 'every lazy screen exports a component').toEqual([]);
  });

  it('never registers the same route with two different components', async () => {
    const owners = new Map<string, Set<unknown>>();
    for (const path of Object.keys(REGISTERS)) {
      const mod = (await REGISTERS[path]!()) as Record<string, unknown>;
      clearPages();
      for (const fn of registerFns(mod)) fn();
      for (const page of getAllPages()) {
        const seen = owners.get(page.route) ?? new Set<unknown>();
        seen.add(page.component);
        owners.set(page.route, seen);
      }
    }
    const collisions = [...owners.entries()]
      .filter(([, components]) => components.size > 1)
      .map(([route, components]) => route + ' (' + components.size + ' components)');
    // Two features claiming one route is last-write-wins in registerPage, so the
    // loser silently disappears from the nav. Pinned as a list rather than a
    // count so a future collision names itself.
    expect(collisions).toEqual([]);
  });
});
