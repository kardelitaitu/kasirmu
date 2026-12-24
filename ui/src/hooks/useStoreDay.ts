//! The store's current calendar day, kept LIVE across midnight.
//!
//! Every dashboard figure labelled "today" is a server-side read of the store's
//! current day (`export_daily_summary_scoped` takes no date at all). A screen that
//! fetches once per session token therefore keeps showing YESTERDAY'S takings under
//! that label for as long as the window stays open — a 24-hour store reads the wrong
//! day until somebody reloads. Measured 2026-12-24: a widget mounted at 23:59:50Z
//! made exactly ONE request after the store day turned over.
//!
//! The anchor is the STORE's day (REP-03), never the device's: `isoToday` shifts the
//! instant by the store offset, so a +07:00 store turns over at 17:00Z.
//!
//! A timer alone is not enough — a background tab throttles timers and a suspended
//! laptop fires them arbitrarily late — so the hook also rechecks on visibility and
//! window focus, and re-arms itself from a fresh computation each time.

import { useEffect, useState } from 'react';
import { FALLBACK_STORE_TZ, isoToday, storeOffsetMs } from '@/features/analytics/analytics-data';

/**
 * Milliseconds from `now` until the store's next midnight.
 *
 * Exported for its own test: the boundary arithmetic is the part that goes wrong
 * silently (a DST-less offset store still has 23/25-hour days if a preset ever
 * gains one), and it is cheaper to pin than the timer.
 */
export function msUntilNextStoreDay(storeTz?: string | null, now: number = Date.now()): number {
  const offset = storeOffsetMs(storeTz ?? FALLBACK_STORE_TZ);
  const local = now + offset;
  const nextLocalMidnight = (Math.floor(local / 86_400_000) + 1) * 86_400_000;
  return Math.max(nextLocalMidnight - local, 0);
}

/**
 * The store's current day as `YYYY-MM-DD`, re-rendering when it changes.
 *
 * Put the returned value in a fetch effect's dependency list and the effect re-runs
 * at the store's midnight, which is what a tile labelled "today" needs.
 */
export function useStoreDay(storeTz?: string | null): string {
  const [day, setDay] = useState(() => isoToday(storeTz));

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let disposed = false;

    const schedule = () => {
      if (disposed) return;
      // +1s lands the timer AFTER the boundary rather than on it, so the recomputed
      // day cannot round back into the one that just ended.
      timer = setTimeout(() => {
        if (disposed) return;
        setDay(isoToday(storeTz));
        schedule();
      }, msUntilNextStoreDay(storeTz) + 1_000);
    };

    const recheck = () => {
      if (disposed) return;
      // setDay is a no-op render when the string is unchanged, so this is safe to
      // call on every focus.
      setDay(isoToday(storeTz));
      if (timer) clearTimeout(timer);
      schedule();
    };

    schedule();
    const onVisibility = () => {
      if (document.visibilityState === 'visible') recheck();
    };
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('focus', recheck);

    return () => {
      disposed = true;
      if (timer) clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('focus', recheck);
    };
  }, [storeTz]);

  return day;
}