import { describe, expect, it } from 'vitest';
import { formatStoreTimestamp, storeDayOf } from '@/features/sales/eodReportRows';

// The instant formatter that replaced a bare toLocaleString() on the sales-history
// table, its CSV export and the receipt detail (round 95). Those sites read the
// DEVICE zone, so the same sale exported from two machines wrote two different
// cells -- and a +07:00 store exporting from a UTC laptop filed every row seven
// hours early, disagreeing with the store DAY the same file named in its filename.
describe('formatStoreTimestamp', () => {
  it('prints the store wall clock, not the host zone', () => {
    // 10:00Z is 17:00 in a +07:00 store and 10:00 in UTC: two different strings
    // for one instant, and only the first one is the store's own clock.
    expect(formatStoreTimestamp('2026-07-07T10:00:00.000Z', '+07:00', 'en-US')).toContain('5:00:00 PM');
    expect(formatStoreTimestamp('2026-07-07T10:00:00.000Z', 'UTC', 'en-US')).toContain('10:00:00 AM');
    expect(formatStoreTimestamp('2026-07-07T10:00:00.000Z', '-05:00', 'en-US')).toContain('5:00:00 AM');
  });

  it('agrees with storeDayOf about which day the instant fell on', () => {
    // 19:30Z on 07-08 is 02:30 on 07-09 in the store. The day the filter buckets
    // the row into and the day its printed stamp reads must be the same day.
    const instant = '2026-07-08T19:30:00.000Z';
    expect(storeDayOf(new Date(instant), '+07:00')).toBe('2026-07-09');
    expect(formatStoreTimestamp(instant, '+07:00', 'en-US')).toContain('7/9/2026');
  });

  it('falls back to the documented anchor when the zone is unknown', () => {
    // null means the store profile has not loaded; the anchor is UTC, never the host.
    expect(formatStoreTimestamp('2026-07-07T10:00:00.000Z', null, 'en-US')).toContain('10:00:00 AM');
    expect(formatStoreTimestamp('2026-07-07T10:00:00.000Z', undefined, 'en-US')).toContain('10:00:00 AM');
  });

  it('renders an unreadable instant as the same gap the cashier column uses', () => {
    expect(formatStoreTimestamp('not-a-date', '+07:00', 'en-US')).toBe('\u2014');
    expect(formatStoreTimestamp(Number.NaN, '+07:00', 'en-US')).toBe('\u2014');
  });
});
