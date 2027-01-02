import { useState, useCallback, useMemo } from 'react';

import type { ReactNode } from 'react';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { getBundle, getAvailableLocales, getLocaleLabel } from './index';
import type { LocaleCode } from './index';
import { LocaleContext, type LocaleContextValue } from './locale-context';

interface LocaleProviderProps {
  children: ReactNode;
}

const STORAGE_KEY = 'kasirmu-locale';
const LEGACY_LOCALE = 'oz-pos-locale';

// Migrate legacy locale key on first load after upgrade.
try {
  const legacyValue = localStorage.getItem(LEGACY_LOCALE);
  if (legacyValue !== null && localStorage.getItem(STORAGE_KEY) === null) {
    localStorage.setItem(STORAGE_KEY, legacyValue);
  }
  localStorage.removeItem(LEGACY_LOCALE);
} catch { /* localStorage unavailable */ }

/**
 * Read the stored per-user locale, or `null` when none is stored OR
 * storage itself is unavailable (blocked/full profile: `getItem` can
 * throw `SecurityError`). Boot must not blank because a preference
 * could not be read — the negotiation simply proceeds as if this
 * profile never chose, exactly as the legacy-key migration above
 * already tolerates.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function readStoredLocale(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

/** Supported locale codes, ordered for lookup. */
const SUPPORTED_LOCALES: LocaleCode[] = ['en', 'id'];

/**
 * Resolve the initial locale for this session.
 *
 * 1. If the user previously chose a locale, restore it from localStorage.
 * 2. Otherwise, try to match the browser's preferred language(s) against
 *    the supported locales.
 * 3. Fall back to Indonesian (`'id'`) as the application default when no
 *    match is found.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function resolveInitialLocale(): LocaleCode {
  // Narrowed by primary subtag like every other input: the stored value
  // is not guaranteed to be the bare code `setLocale` writes today (the
  // legacy-key migration copies its value verbatim), and a full tag
  // read as "never chose" would hand the choice to the org default.
  const stored = toSupportedLocale(readStoredLocale());
  if (stored) return stored;

  return browserPreferredLocale() ?? 'id';
}

/** Browser language preferences in order, empty when unavailable. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function preferredBrowserLanguages(): string[] {
  if (typeof navigator === 'undefined') return [];
  return [navigator.language, ...(navigator.languages ?? [])];
}

/**
 * First browser preference naming a supported locale, or `null` when
 * none does. Primary-subtag equality, never a bare prefix: 'ido' (Ido)
 * starts with 'id' but is not Indonesian, and prefix-matching it would
 * short-circuit past a supported preference later in the list. Same
 * narrowing the org default already goes through.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function browserPreferredLocale(): LocaleCode | null {
  for (const lang of preferredBrowserLanguages()) {
    const matched = toSupportedLocale(lang);
    if (matched) return matched;
  }
  return null;
}

/**
 * The stored per-user override, or `null` when this browser profile has no
 * explicit language choice (slice 4: only then does the org default join
 * the negotiation — an explicit choice always wins).
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function storedUserLocale(): LocaleCode | null {
  return toSupportedLocale(readStoredLocale());
}

/**
 * Narrow a raw BCP-47 tag (e.g. `id-ID` from the regional chain) to a
 * supported locale code by its primary subtag; `null` when the tag names
 * no locale this build ships a bundle for.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function toSupportedLocale(raw: string | null): LocaleCode | null {
  if (!raw) return null;
  const primary = (raw.trim().toLowerCase().split('-')[0] ?? '').trim();
  return SUPPORTED_LOCALES.find((code) => code === primary) ?? null;
}

/**
 * Provides locale state and the Fluent localisation provider to the
 * component tree. Persists the user's choice to localStorage and
 * initialises from the stored value, the browser language, or the
 * application default (`'id'`).
 *
 * Negotiation order (regional slice 4, todo-global-saas-2.md slice queue #4):
 * stored per-user choice → org/entity default (pushed in by
 * `OrgLocaleSync` through one read of the slice-1 chain, never persisted)
 * → browser language → built-in `'id'`. A stored choice therefore keeps
 * winning over the org default, and the org default only reaches devices
 * whose profile never made an explicit choice.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function LocaleProvider({ children }: LocaleProviderProps) {
  // The explicit per-user choice: restored from localStorage at mount,
  // written by `setLocale`. `null` = this profile never chose.
  const [explicitLocale, setExplicitLocale] = useState<LocaleCode | null>(storedUserLocale);
  // Browser/boot resolution — the pre-slice-4 behavior (browser → 'id').
  const [initialLocale] = useState<LocaleCode>(resolveInitialLocale);
  // Org/entity default from the regional chain (slice 4); `null` when the
  // org has no usable default configured.
  const [orgDefaultLocale, setOrgDefaultLocaleState] = useState<LocaleCode | null>(null);

  const locale = explicitLocale ?? orgDefaultLocale ?? initialLocale;

  const bundle = useMemo(() => getBundle(locale), [locale]);

  const setLocale = useCallback((code: LocaleCode) => {
    setExplicitLocale(code);
    try {
      localStorage.setItem(STORAGE_KEY, code);
    } catch {
      // Persisting is best-effort: a quota/blocked-storage failure must
      // not crash the switch the user just asked for — it still applies
      // for this session, it just will not survive a restart.
    }
  }, []);

  const setOrgDefaultLocale = useCallback((raw: string | null) => {
    setOrgDefaultLocaleState(toSupportedLocale(raw));
  }, []);

  const l10n = useMemo(() => new ReactLocalization([bundle]), [bundle]);

  const value: LocaleContextValue = {
    locale,
    setLocale,
    availableLocales: getAvailableLocales(),
    getLocaleLabel,
    orgDefaultLocale,
    setOrgDefaultLocale,
  };

  return (
    <LocaleContext.Provider value={value}>
      <LocalizationProvider l10n={l10n}>
        {children}
      </LocalizationProvider>
    </LocaleContext.Provider>
  );
}
