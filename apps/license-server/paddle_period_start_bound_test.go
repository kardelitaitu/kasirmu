package main

// Twin of the billing-period-end bound (subscriptionTimes): a signed
// Paddle snapshot whose current_billing_period.starts_at is absurd
// (dashboard misconfiguration or provider anomaly) must not be honoured
// verbatim. Persisted and re-signed as-is, a far-future start inverts
// the licence validity window (starts millennia after it expires, so a
// paying tenant reads as not-yet-valid) and, because activate/status/
// renew all resolve the current subscription by latest starts_at, it
// permanently shadows every legitimate later subscription. Same
// ten-year house bound as the period end: a start beyond it, or
// unparseable, is treated like an absent one and falls back to now,
// while a parseable period end still stands.

import (
	"testing"
	"time"
)

func TestSubscriptionTimesAbsurdBillingPeriodStartFallsBack(t *testing.T) {
	now := time.Now().UTC()
	parse := func(s string) time.Time {
		t.Helper()
		tm, err := time.Parse(time.RFC3339, s)
		if err != nil {
			t.Fatalf("parse %q: %v", s, err)
		}
		return tm
	}
	mk := func(starts, ends string) *paddleSubscription {
		s := &paddleSubscription{}
		s.CurrentBillingPeriod = &struct {
			StartsAt string `json:"starts_at"`
			EndsAt   string `json:"ends_at"`
		}{StartsAt: starts, EndsAt: ends}
		return s
	}
	ends := now.AddDate(1, 0, 0)

	// Beyond ten years: start falls back to now, never the stated
	// start; the sane period end still stands.
	for _, start := range []time.Time{
		now.AddDate(10, 0, 2),
		now.AddDate(100, 0, 0),
		time.Date(9999, 12, 31, 0, 0, 0, 0, time.UTC), // fixed-date: absurd provider period-start input the ten-year bound must reject, never a validity window
	} {
		starts, exp := subscriptionTimes(mk(start.Format(time.RFC3339), ends.Format(time.RFC3339)), "pro")
		if d := parse(starts).Sub(now); d < -time.Minute || d > time.Minute {
			t.Errorf("period start %s: starts_at %s, want fallback to now", start, starts)
		}
		if got := parse(exp); !got.Equal(ends.Truncate(time.Second)) {
			t.Errorf("period start %s: expiry %s, want stated end %s", start, exp, ends.Format(time.RFC3339))
		}
	}

	// Unparseable or absent start: same fallback to now, end stands.
	for _, start := range []string{"not-a-date", ""} {
		starts, exp := subscriptionTimes(mk(start, ends.Format(time.RFC3339)), "pro")
		if d := parse(starts).Sub(now); d < -time.Minute || d > time.Minute {
			t.Errorf("period start %q: starts_at %s, want fallback to now", start, starts)
		}
		if got := parse(exp); !got.Equal(ends.Truncate(time.Second)) {
			t.Errorf("period start %q: expiry %s, want stated end %s", start, exp, ends.Format(time.RFC3339))
		}
	}

	// At or inside the bound the stated period start still stands.
	for _, start := range []time.Time{
		now.AddDate(0, -1, 0),
		now.AddDate(10, 0, -1),
	} {
		starts, _ := subscriptionTimes(mk(start.Format(time.RFC3339), ends.Format(time.RFC3339)), "pro")
		if got := parse(starts); !got.Equal(start.Truncate(time.Second)) {
			t.Errorf("period start %s: starts_at %s, want stated start", start, starts)
		}
	}
}
