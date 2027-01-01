package main

// A signed Paddle snapshot whose billing_cycle frequency is absurd
// (dashboard misconfiguration or provider anomaly) must not mint a
// signed licence expiring millennia out, and a frequency large enough
// to overflow the week arithmetic must not wrap the expiry into the
// past for a paying tenant. The house bound for a granted term is ten
// years (admin grant: months <= 120, expires_at within 10 years); a
// cycle beyond it is treated like an unparseable billing period and
// falls back to the tier default expiry instead of being honoured.

import (
	"testing"
	"time"
)

func TestSubscriptionTimesAbsurdBillingCycleFrequencyFallsBack(t *testing.T) {
	now := time.Now().UTC()
	parse := func(s string) time.Time {
		t.Helper()
		tm, err := time.Parse(time.RFC3339, s)
		if err != nil {
			t.Fatalf("parse %q: %v", s, err)
		}
		return tm
	}
	mk := func(interval string, freq int) *paddleSubscription {
		s := &paddleSubscription{}
		s.BillingCycle = &struct {
			Interval  string `json:"interval"`
			Frequency int    `json:"frequency"`
		}{Interval: interval, Frequency: freq}
		return s
	}

	// Beyond ten years in any unit: tier default (pro = 1 year), never
	// the stated cycle, and never in the past.
	for _, tc := range []struct {
		interval string
		freq     int
	}{
		{"year", 11},
		{"year", 100000},
		{"month", 121},
		{"week", 522},
		{"week", 1 << 62},
		{"day", 3654},
		{"fortnight", 100000},
	} {
		_, exp := subscriptionTimes(mk(tc.interval, tc.freq), "pro")
		got := parse(exp)
		if !got.After(now.AddDate(0, 11, 0)) || got.After(now.AddDate(1, 1, 0)) {
			t.Errorf("cycle %s x%d: expiry %s, want tier-default ~1 year", tc.interval, tc.freq, exp)
		}
	}

	// At or inside the bound the stated cycle still stands.
	for _, tc := range []struct {
		interval string
		freq     int
		wantDays int
	}{
		{"year", 10, 3650},
		{"month", 12, 365},
		{"week", 52, 364},
		{"day", 30, 30},
	} {
		_, exp := subscriptionTimes(mk(tc.interval, tc.freq), "pro")
		days := int(parse(exp).Sub(now).Hours() / 24)
		if days < tc.wantDays-3 || days > tc.wantDays+3 {
			t.Errorf("cycle %s x%d: expiry in %d days, want ~%d", tc.interval, tc.freq, days, tc.wantDays)
		}
	}
}
