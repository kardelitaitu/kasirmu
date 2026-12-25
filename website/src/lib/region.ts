/**
 * Region helper — reads/writes the user's selected region from localStorage.
 *
 * The region determines:
 * 1. Which pricing to show (USD for global, IDR for Indonesia)
 * 2. Which payment provider to use (Paddle for global, Midtrans for Indonesia)
 *
 * Set during signup (SignupForm.tsx) and persisted in localStorage as
 * `oz_region`. Falls back to 'global' when unset.
 */
export type Region = 'global' | 'id';

/** The one spelling of the storage key; SiteHead's pre-paint script receives it via define:vars. */
export const REGION_STORAGE_KEY = 'oz_region';
const STORAGE_KEY = REGION_STORAGE_KEY;

export function getExplicitRegion(): Region | null {
  if (typeof window === 'undefined') return null;
  const stored = localStorage.getItem(STORAGE_KEY);
  return stored === 'id' || stored === 'global' ? stored : null;
}

export function getRegion(): Region {
  // Validate through getExplicitRegion: a stale/corrupt stored value must
  // fall back to 'global', never leak through a cast into pricing display
  // or payment routing.
  return getExplicitRegion() ?? 'global';
}

/** Same-tab region change broadcast; `storage` only fires cross-tab. */
export const REGION_CHANGE_EVENT = 'oz-region-change';

export function setRegion(region: Region): void {
  if (typeof window !== 'undefined') {
    localStorage.setItem(STORAGE_KEY, region);
    window.dispatchEvent(new CustomEvent(REGION_CHANGE_EVENT, { detail: region }));
  }
}

export function isIndonesia(): boolean {
  return getRegion() === 'id';
}
