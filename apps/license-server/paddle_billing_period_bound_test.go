package main

// Twin of the billing-cycle frequency bound: a signed Paddle snapshot
// whose current_billing_period.ends_at is absurd (dashboard
// misconfiguration or provider anomaly) must not mint a signed licence
// expiring millennia out. The house bound for a granted term is ten
// years (admin grant: months <= 120, expires_at within 10 years); a
// period end beyond it is treated like an unparseable billing period
// and falls back to the tier default expiry instead of being honoured.

import (
	"testing"
	"time"
)

func TestSubscriptionTimesAbsurdBillingPeriodEndFallsBack(t *testing.T) {
	now := time.Now().UTC()
	parse := func(s string) time.Time {
		t.Helper()
		tm, err := time.Parse(time.RFC3339, s)
		if err != nil {
			t.Fatalf("parse %q: %v", s, err)
		}
		return tm
	}
	mk := func(starts, ends time.Time) *paddleSubscription {
		s := &paddleSubscription{}
		s.CurrentBillingPeriod = &struct {
			StartsAt string `json:"starts_at"`
			EndsAt   string `json:"ends_at"`
		}{StartsAt: starts.Format(time.RFC3339), EndsAt: ends.Format(time.RFC3339)}
		return s
	}

	// Beyond ten years: tier default (pro = 1 year), never the stated
	// period end. A parseable period start still stands.
	start := now.AddDate(0, -1, 0)
	for _, ends := range []time.Time{
		now.AddDate(10, 0, 2),
		now.AddDate(100, 0, 0),
		time.Date(9999, 12, 31, 0, 0, 0, 0, time.UTC), // fixed-date: absurd provider period-end input the ten-year bound must reject, never a validity window
	} {
		starts, exp := subscriptionTimes(mk(start, ends), "pro")
		if got := parse(starts); !got.Equal(start.Truncate(time.Second)) {
			t.Errorf("period end %s: starts_at %s, want stated start %s", ends, starts, start.Format(time.RFC3339))
		}
		got := parse(exp)
		if !got.After(now.AddDate(0, 11, 0)) || got.After(now.AddDate(1, 1, 0)) {
			t.Errorf("period end %s: expiry %s, want tier-default ~1 year", ends, exp)
		}
	}

	// At or inside the bound the stated period end still stands.
	for _, ends := range []time.Time{
		now.AddDate(1, 0, 0),
		now.AddDate(10, 0, -1),
	} {
		_, exp := subscriptionTimes(mk(start, ends), "pro")
		if got := parse(exp); !got.Equal(ends.Truncate(time.Second)) {
			t.Errorf("period end %s: expiry %s, want stated end", ends, exp)
		}
	}
}
