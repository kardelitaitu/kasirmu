// jsdom-specific vitest setup.
//
// Make `window.location.href` assignment inert, so a redirect cannot reach
// jsdom's `Not implemented: navigation (except hash changes)` handler. The
// default jsdom setter logs that error and does nothing -- fine in a browser,
// but vitest surfaces those console errors as test failures, so a redirect
// that fires before any per-test override is in place turns the suite red.
//
// ONLY `href` (plus assign/replace) is redefined. An earlier version of this
// file replaced the whole `location` object, which silently dropped `search`,
// `pathname` and the rest -- and `PairView` reads the pairing code from
// `window.location.search`, so five pair-view tests failed with "No pairing
// code found". Never swap the object; override the one member that has to be
// inert.
//
// No-op when `window` is undefined: the website suite runs most tests under
// the `node` environment, and setupFiles run for every test file.
if (typeof window !== 'undefined' && typeof window.location !== 'undefined') {
  const loc = window.location as unknown as Record<string, unknown>;
  let href = String(loc.href);
  try {
    Object.defineProperty(loc, 'href', {
      configurable: true,
      get() {
        return href;
      },
      set(v: string) {
        href = String(v);
      },
    });
    Object.defineProperty(loc, 'assign', {
      configurable: true,
      value(v: string) {
        href = String(v);
      },
    });
    Object.defineProperty(loc, 'replace', {
      configurable: true,
      value(v: string) {
        href = String(v);
      },
    });
  } catch {
    // jsdom may lock these members; the per-test overrides in
    // src/components/__tests__/auth-form.test.tsx still cover that case.
  }
}

// Web Storage in the jsdom environment: SHIMMED, because it is genuinely absent.
//
// Node (>= 22.6 -- the floor website/package.json declares) defines its own
// `localStorage` global backed by `--localstorage-file`; without the flag the
// accessor warns ("localStorage is not available because --localstorage-file was
// not provided") and reads as undefined. vitest 4's jsdom environment populates
// globalThis from the jsdom window, and that copy cannot shadow Node's accessor,
// so `localStorage` AND `window.localStorage` are both undefined in every jsdom
// test. Measured 2026-12-08: 150 tests across 10 files failed with "Cannot read
// properties of undefined (reading 'getItem')" -- identically on node 24 and
// node 26, from the same lockfile CI installs (vitest 4.1.10 + jsdom 24.1.3), so
// it is not a version drift. jsdom itself is fine (a direct `new JSDOM('', {url})`
// exposes window.localStorage); the loss is in the environment's global
// population. `sessionStorage` survives the copy untouched -- hence this file.
//
// The TWO stores, and why this file bridges them: vitest's jsdom environment
// hands the test file a populated MIRROR of the jsdom window, while a script
// injected as a <script> element (apply-theme.test.ts) executes against the REAL
// window -- document.defaultView. Writing on the mirror and reading on the real
// one are two different stores, so a shim must install ONE instance on both, and
// prefer the real window's own Storage when jsdom provided it.
if (typeof window !== 'undefined') {
  const makeStorage = (): Storage => {
    const map = new Map<string, string>();
    return {
      get length() { return map.size; },
      clear() { map.clear(); },
      getItem(k: string) { return map.has(k) ? map.get(k)! : null; },
      key(i: number) { return [...map.keys()][i] ?? null; },
      removeItem(k: string) { map.delete(k); },
      setItem(k: string, v: string) { map.set(k, String(v)); },
    } as Storage;
  };
  const realWindow =
    typeof document !== 'undefined' && document.defaultView
      ? (document.defaultView as unknown as Storage & Window)
      : undefined;
  const storage: Storage =
    realWindow && typeof realWindow.localStorage !== 'undefined' && realWindow.localStorage
      ? realWindow.localStorage
      : makeStorage();
  const install = (target: object, name: string) => {
    try {
      Object.defineProperty(target, name, { configurable: true, value: storage });
    } catch {
      // non-configurable on some builds -- skip rather than throw in setup
    }
  };
  if (typeof window.localStorage === 'undefined') install(window, 'localStorage');
  if (realWindow && realWindow !== (window as unknown as object)) {
    if (typeof realWindow.localStorage === 'undefined') install(realWindow, 'localStorage');
  }
  install(globalThis, 'localStorage');
}
