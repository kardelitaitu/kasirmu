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
  pricingEventsToCsv,
  pricingEventsToJson,
  pricingSummaryToCsv,
  resolveAbAssignment,
  summarizePricingEvents,
  type PricingEvent,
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

  it('records download/notify/pricing-cta funnel clicks, drops bad platforms', () => {
    recordPricingEvent({ type: 'download_click', platform: 'macos', locale: 'id', variant: null }, 10);
    recordPricingEvent({ type: 'notify_click', platform: 'windows', locale: 'en', variant: null }, 11);
    recordPricingEvent({ type: 'pricing_cta_click', tier: 'free', destination: 'download', variant: null }, 12);
    localStorage.setItem(PRICING_EVENTS_KEY, JSON.stringify([...readPricingEvents(),
      { type: 'download_click', platform: 'ios', locale: 'en', variant: null, ts: 13 }]));
    const events = readPricingEvents();
    expect(events).toHaveLength(3);
    expect(summarizePricingEvents(events)).toMatchObject({ downloadClicks: 1, notifyClicks: 1, pricingCtaClicks: 1 });
    expect(pricingEventsToCsv(events)).toContain('download_click,10,,,id,,,,,,macos,');
  });

  it('clearPricingEvents drains the log for a future vendor hand-off', () => {
    recordPricingEvent({ type: 'pricing_view', variant: null, region: 'id', locale: 'id' }, 1);
    clearPricingEvents();
    expect(readPricingEvents()).toEqual([]);
    expect(localStorage.getItem(PRICING_EVENTS_KEY)).toBeNull();
  });
});

describe('A/B readout aggregation + export (local only)', () => {
  const events: PricingEvent[] = [
    { type: 'pricing_view', variant: 'pro_price', region: 'global', locale: 'en', ts: 1000 },
    { type: 'pricing_view', variant: 'pro_price', region: 'global', locale: 'en', ts: 2000 },
    { type: 'pricing_view', variant: 'control', region: 'global', locale: 'en', ts: 3000 },
    { type: 'pricing_view', variant: null, region: 'id', locale: 'id', ts: 4000 },
    { type: 'bundle_toggle', bundle: 'restaurant_starter', selected: true, variant: 'pro_price', ts: 5000 },
    { type: 'bundle_toggle', bundle: 'restaurant_starter', selected: false, variant: 'pro_price', ts: 6000 },
    { type: 'checkout_click', tier: 'pro', provider: 'paddle', variant: 'pro_price', period: 'monthly', ts: 7000 },
    { type: 'checkout_click', tier: 'pro', provider: 'paddle', variant: 'control', period: 'yearly', ts: 8000 },
    { type: 'checkout_click', tier: 'plus', provider: 'midtrans', variant: null, period: 'monthly', bundle: 'restaurant_starter', ts: 9000 },
  ];

  it('summarizes by variant with views by region and clicks by period/provider', () => {
    const summary = summarizePricingEvents(events);
    expect(summary.totalEvents).toBe(9);
    expect(summary.firstTs).toBe(1000);
    expect(summary.lastTs).toBe(9000);
    const byVariant = Object.fromEntries(summary.byVariant.map((r) => [r.variant, r]));
    expect(byVariant.pro_price).toMatchObject({
      views: 2, viewsByRegion: { global: 2, id: 0 },
      checkoutClicks: 1, clicksByPeriod: { monthly: 1, yearly: 0 },
      clicksByProvider: { paddle: 1, midtrans: 0 },
      bundleSelected: 1, bundleDeselected: 1, clickThroughRate: 0.5,
    });
    expect(byVariant.control).toMatchObject({ views: 1, checkoutClicks: 1, clickThroughRate: 1 });
    expect(byVariant.unassigned).toMatchObject({
      views: 1, viewsByRegion: { global: 0, id: 1 },
      checkoutClicks: 1, clicksByProvider: { paddle: 0, midtrans: 1 },
    });
    expect(summary.caveats.length).toBeGreaterThan(0);
  });

  it('click-through rate is null, never NaN/Infinity, when a variant has clicks but no views', () => {
    const summary = summarizePricingEvents([
      { type: 'checkout_click', tier: 'pro', provider: 'paddle', variant: 'control', period: 'monthly', ts: 1 },
    ]);
    expect(summary.byVariant.find((r) => r.variant === 'control')?.clickThroughRate).toBeNull();
    expect(summarizePricingEvents([])).toMatchObject({ totalEvents: 0, firstTs: null, lastTs: null });
  });

  it('exports raw events as CSV with escaping and no extra fields', () => {
    const csv = pricingEventsToCsv(events);
    const lines = csv.trimEnd().split('\n');
    expect(lines[0]).toBe('type,ts,variant,region,locale,tier,provider,period,bundle,selected,platform,destination');
    expect(lines).toHaveLength(10);
    expect(lines[1]).toBe('pricing_view,1000,pro_price,global,en,,,,,,,');
    expect(lines[9]).toBe('checkout_click,9000,,,,plus,midtrans,monthly,restaurant_starter,,,');
    const tricky = pricingEventsToCsv([
      { type: 'bundle_toggle', bundle: 'a,"b"', selected: true, variant: null, ts: 5 },
    ]);
    expect(tricky).toContain('"a,""b"""');
  });

  it('exports summary CSV and JSON with caveats, deterministically', () => {
    const summaryCsv = pricingSummaryToCsv(summarizePricingEvents(events));
    expect(summaryCsv.split('\n')[0]).toContain('variant,views,views_global,views_id,checkout_clicks');
    expect(summaryCsv).toContain('pro_price,2,2,0,1,1,0,1,0,1,1,0.5');
    const json = JSON.parse(pricingEventsToJson(events));
    expect(json.events).toHaveLength(9);
    expect(json.summary.totalEvents).toBe(9);
    expect(json.caveats.join(' ')).toMatch(/not.*purchase|intent/i);
    expect(pricingEventsToJson(events)).toBe(pricingEventsToJson(events));
  });
});
