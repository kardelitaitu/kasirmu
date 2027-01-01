/**
 * Tests for `LocaleProvider` / `LocaleContext` — locale resolution and
 * persistence.
 *
 * The provider resolves the initial locale from localStorage, then the
 * browser language, then falls back to 'id'; `setLocale` persists the
 * choice and swaps the Fluent bundle. Tested via renderHook with a
 * controlled navigator + localStorage.
 */

import { describe, expect, it, beforeEach, afterEach, vi } from 'vitest';
import { renderHook, act, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { LocaleProvider } from '@/i18n/LocaleContext';
import { LocaleContext } from '@/i18n/locale-context';
import { useContext } from 'react';

const STORAGE_KEY = 'kasirmu-locale';

function wrapper({ children }: { children: ReactNode }) {
  return <LocaleProvider>{children}</LocaleProvider>;
}

describe('LocaleProvider', () => {
  const originalLanguage = navigator.language;
  const originalLanguages = navigator.languages;

  beforeEach(() => {
    localStorage.clear();
    Object.defineProperty(navigator, 'language', { value: 'en-US', configurable: true });
    Object.defineProperty(navigator, 'languages', { value: ['en-US'], configurable: true });
  });

  afterEach(() => {
    Object.defineProperty(navigator, 'language', { value: originalLanguage, configurable: true });
    Object.defineProperty(navigator, 'languages', { value: originalLanguages, configurable: true });
  });

  it('matches the browser language when nothing is stored', () => {
    // en-US → 'en'.
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.locale).toBe('en');
  });

  it('matches a secondary language from navigator.languages', () => {
    Object.defineProperty(navigator, 'language', { value: 'fr-FR', configurable: true });
    Object.defineProperty(navigator, 'languages', { value: ['fr-FR', 'id-ID'], configurable: true });
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.locale).toBe('id');
  });

  it('does not prefix-match an unsupported language sharing a supported code', () => {
    // 'ido' is Ido, a distinct language whose primary subtag merely
    // STARTS with 'id'. Browser negotiation must compare the primary
    // subtag (as the org-default narrowing already does), not a bare
    // prefix -- otherwise the unsupported first preference short-circuits
    // and the supported 'en-US' behind it is never reached.
    Object.defineProperty(navigator, 'language', { value: 'ido', configurable: true });
    Object.defineProperty(navigator, 'languages', { value: ['ido', 'en-US'], configurable: true });
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.locale).toBe('en');
  });

  it('restores a stored locale with priority over the browser', () => {
    localStorage.setItem(STORAGE_KEY, 'id');
    Object.defineProperty(navigator, 'language', { value: 'en-US', configurable: true });
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.locale).toBe('id');
  });

  it('falls back to id when the browser language does not match', () => {
    Object.defineProperty(navigator, 'language', { value: 'fr-FR', configurable: true });
    Object.defineProperty(navigator, 'languages', { value: ['fr-FR', 'de-DE'], configurable: true });
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.locale).toBe('id');
  });

  it('ignores a corrupt stored value and falls through to the browser', () => {
    localStorage.setItem(STORAGE_KEY, 'zz');
    Object.defineProperty(navigator, 'language', { value: 'en-GB', configurable: true });
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.locale).toBe('en');
  });

  it('setLocale persists the choice and exposes it', () => {
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setLocale('id'));
    expect(result.current.locale).toBe('id');
    expect(localStorage.getItem(STORAGE_KEY)).toBe('id');
  });

  it('setLocale swaps the Fluent bundle', async () => {
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setLocale('id'));
    await waitFor(() => {
      // After the bundle swap, a known shared id resolves.
      expect(result.current.getLocaleLabel('id')).toBe('locale-id');
    });
  });

  it('boots from the browser language when localStorage reads throw', () => {
    // Blocked/full storage (SecurityError on access) must not blank the
    // app: the legacy-key migration already tolerates unavailable
    // storage, so boot resolution must too — no stored choice exists,
    // and the browser heuristic (en-US here) answers.
    const spy = vi.spyOn(localStorage, 'getItem').mockImplementation(() => {
      throw new DOMException('storage unavailable', 'SecurityError');
    });
    try {
      const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
      expect(result.current.locale).toBe('en');
      // No explicit choice could be read, so the org default may join.
      act(() => result.current.setOrgDefaultLocale('id-ID'));
      expect(result.current.locale).toBe('id');
    } finally {
      spy.mockRestore();
    }
  });

  it('setLocale still switches in-session when persisting throws', () => {
    // QuotaExceededError on write: the language switch the user just
    // asked for must apply for this session, not surface as a crash.
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    const spy = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
      throw new DOMException('quota exceeded', 'QuotaExceededError');
    });
    try {
      act(() => result.current.setLocale('id'));
      expect(result.current.locale).toBe('id');
    } finally {
      spy.mockRestore();
    }
  });

  it('exposes available locales and the label helper', () => {
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.availableLocales).toEqual(['en', 'id']);
    expect(result.current.getLocaleLabel('en')).toBe('locale-en');
    expect(result.current.getLocaleLabel('id')).toBe('locale-id');
  });
});

// ── org/entity default locale (regional slice 4) ────────────────────

describe('LocaleProvider org default (slice 4)', () => {
  const originalLanguage = navigator.language;
  const originalLanguages = navigator.languages;

  beforeEach(() => {
    localStorage.clear();
    Object.defineProperty(navigator, 'language', { value: 'en-US', configurable: true });
    Object.defineProperty(navigator, 'languages', { value: ['en-US'], configurable: true });
  });

  afterEach(() => {
    Object.defineProperty(navigator, 'language', { value: originalLanguage, configurable: true });
    Object.defineProperty(navigator, 'languages', { value: originalLanguages, configurable: true });
  });

  it('THE COLLISION PIN: a stored per-user choice beats the org default', () => {
    // Org pushes 'id' (e.g. the chain resolved id-ID); the user's profile
    // chose 'en' long ago. The user keeps winning — the org default is
    // read-only influence, never an override.
    localStorage.setItem(STORAGE_KEY, 'en');
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setOrgDefaultLocale('id-ID'));
    expect(result.current.locale).toBe('en');
    // And the org default never persisted over the user's choice.
    expect(localStorage.getItem(STORAGE_KEY)).toBe('en');
  });

  it('a stored BCP-47 choice still beats the org default', () => {
    // The stored value is the user's explicit choice, but it is not
    // guaranteed to be the bare code setLocale writes today: the legacy
    // key migration copies its value verbatim, and older/other writers
    // store full tags. Navigator and org-default inputs are narrowed by
    // primary subtag; the stored path compared strictly, so 'en-US'
    // read as "never chose" and the org default overrode the user.
    localStorage.setItem(STORAGE_KEY, 'en-US');
    Object.defineProperty(navigator, 'language', { value: 'id-ID', configurable: true });
    Object.defineProperty(navigator, 'languages', { value: ['id-ID'], configurable: true });
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    expect(result.current.locale).toBe('en');
    act(() => result.current.setOrgDefaultLocale('id-ID'));
    expect(result.current.locale).toBe('en');
  });

  it('org default wins over the browser heuristic when no choice is stored', () => {
    // Browser says en-US; the org default is Indonesian (id-ID). With no
    // stored choice the org default answers.
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setOrgDefaultLocale('id-ID'));
    expect(result.current.locale).toBe('id');
  });

  it('narrowes a BCP-47 tag to its supported primary subtag', () => {
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setOrgDefaultLocale('id-ID'));
    expect(result.current.orgDefaultLocale).toBe('id');
  });

  it('ignores an org default for an unsupported locale', () => {
    // ja-JP ships no bundle: the negotiation must not switch to it — the
    // browser heuristic (en-US here) keeps answering.
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setOrgDefaultLocale('ja-JP'));
    expect(result.current.orgDefaultLocale).toBeNull();
    expect(result.current.locale).toBe('en');
  });

  it('clearing the org default falls back to the browser heuristic', () => {
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setOrgDefaultLocale('id-ID'));
    expect(result.current.locale).toBe('id');
    act(() => result.current.setOrgDefaultLocale(null));
    expect(result.current.locale).toBe('en');
  });

  it('setLocale after an org default persists the explicit choice and wins', () => {
    const { result } = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => result.current.setOrgDefaultLocale('id-ID'));
    expect(result.current.locale).toBe('id');
    act(() => result.current.setLocale('en'));
    expect(result.current.locale).toBe('en');
    // The explicit choice is the persisted user preference…
    expect(localStorage.getItem(STORAGE_KEY)).toBe('en');
    // …and still wins on the next boot with the org default present.
    const second = renderHook(() => useContext(LocaleContext), { wrapper });
    act(() => second.result.current.setOrgDefaultLocale('id-ID'));
    expect(second.result.current.locale).toBe('en');
  });
});
