// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from 'vitest';
import {
  AB_ASSIGNMENT_KEY,
  PRICING_EVENTS_KEY,
  PRICING_EVENTS_MAX,
  clearPricingEvents,
  getStoredAbAssignment,
  readPricingEvents,
  recordPricingEvent,
  resolveAbAssignment,
} from '../ab-test';

describe('A/B assignment persistence', () => {
  beforeEach(() => localStorage.clear());

  it('explicit ?ab=pro_price persists and a later visit without the param keeps it', () => {
    expect(resolveAbAssignment('?ab=pro_price')).toBe('pro_price');
    expect(localStorage.getItem(AB_ASSIGNMENT_KEY)).toBe('pro_price');
    expect(resolveAbAssignment('')).toBe('pro_price');
  });

  it('explicit ?ab=control overrides a stored variant and sticks', () => {
    localStorage.setItem(AB_ASSIGNMENT_KEY, 'pro_price');
    expect(resolveAbAssignment('?ab=control')).toBe('control');
    expect(resolveAbAssignment('?utm=x')).toBe('control');
  });

  it('unrecognized param and corrupt stored values assign nothing', () => {
    expect(resolveAbAssignment('?ab=pro_price_evil')).toBeNull();
    expect(localStorage.getItem(AB_ASSIGNMENT_KEY)).toBeNull();
    localStorage.setItem(AB_ASSIGNMENT_KEY, 'pro_price_evil');
    expect(getStoredAbAssignment()).toBeNull();
    expect(resolveAbAssignment('')).toBeNull();
  });

  it('no param and no stored assignment stays unassigned (no forced bucketing)', () => {
    expect(resolveAbAssignment('')).toBeNull();
    expect(localStorage.getItem(AB_ASSIGNMENT_KEY)).toBeNull();
  });
});

describe('pricing outcome event log (local only)', () => {
  beforeEach(() => localStorage.clear());

  it('records typed events with a timestamp and reads them back in order', () => {
    recordPricingEvent({ type: 'pricing_view', variant: 'pro_price', region: 'global', locale: 'en' }, 1000);
    recordPricingEvent({ type: 'bundle_toggle', bundle: 'restaurant_starter', selected: true, variant: null }, 2000);
    recordPricingEvent(
      { type: 'checkout_click', tier: 'pro', provider: 'paddle', variant: 'control', period: 'monthly' },
      3000,
    );
    expect(readPricingEvents()).toEqual([
      { type: 'pricing_view', variant: 'pro_price', region: 'global', locale: 'en', ts: 1000 },
      { type: 'bundle_toggle', bundle: 'restaurant_starter', selected: true, variant: null, ts: 2000 },
      { type: 'checkout_click', tier: 'pro', provider: 'paddle', variant: 'control', period: 'monthly', ts: 3000 },
    ]);
  });

  it('caps the ring buffer, dropping oldest first', () => {
    for (let i = 0; i < PRICING_EVENTS_MAX + 5; i++) {
      recordPricingEvent({ type: 'pricing_view', variant: null, region: 'global', locale: 'en' }, i);
    }
    const events = readPricingEvents();
    expect(events).toHaveLength(PRICING_EVENTS_MAX);
    expect(events[0].ts).toBe(5);
    expect(events[events.length - 1].ts).toBe(PRICING_EVENTS_MAX + 4);
  });

  it('drops malformed stored entries instead of trusting the blob', () => {
    localStorage.setItem(
      PRICING_EVENTS_KEY,
      JSON.stringify([
        { type: 'pricing_view', variant: 'pro_price', region: 'global', locale: 'en', ts: 1 },
        { type: 'checkout_click', tier: 'pro', provider: 'evil', variant: null, ts: 2 },
        { type: 'pricing_view', variant: 'x', region: 'global', locale: 'en', ts: 3 },
        'garbage',
        { type: 'bundle_toggle', bundle: 'restaurant_starter', selected: 'yes', variant: null, ts: 4 },
      ]),
    );
    expect(readPricingEvents()).toEqual([
      { type: 'pricing_view', variant: 'pro_price', region: 'global', locale: 'en', ts: 1 },
    ]);
    localStorage.setItem(PRICING_EVENTS_KEY, 'not json');
    expect(readPricingEvents()).toEqual([]);
  });

  it('clearPricingEvents drains the log for a future vendor hand-off', () => {
    recordPricingEvent({ type: 'pricing_view', variant: null, region: 'id', locale: 'id' }, 1);
    clearPricingEvents();
    expect(readPricingEvents()).toEqual([]);
    expect(localStorage.getItem(PRICING_EVENTS_KEY)).toBeNull();
  });
});
