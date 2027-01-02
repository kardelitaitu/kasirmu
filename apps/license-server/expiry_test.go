package main

import (
	"testing"
	"time"
)

// Tier-table pins for expiry.go. The unknown-tier defaults are deliberate
// (see main_test.go): expiry grants the paid 1y shape, grace the
// plus/pro window, machines the conservative single seat. Case variants
// are unknown tiers — tier keys are exact-match everywhere else, so a
// "Premium" row must not silently collect premium grace.
func TestMaxMachinesForTier_Table(t *testing.T) {
	cases := map[string]int{
		"free": 1, "plus": 2, "pro": 3, "premium": 10,
		"enterprise": 0, // unlimited
		"":           1, "unknown": 1, "Premium": 1, "ENTERPRISE": 1,
	}
	for tier, want := range cases {
		if got := maxMachinesForTier(tier); got != want {
			t.Errorf("maxMachinesForTier(%q) = %d, want %d", tier, got, want)
		}
	}
}

func TestOfflineGraceDays_Table(t *testing.T) {
	cases := map[string]int{
		"free": 7, "plus": 14, "pro": 14, "premium": 30,
		"enterprise": 60, "unknown": 14, "Premium": 14, "": 14,
	}
	for tier, want := range cases {
		if got := offlineGraceDays(tier); got != want {
			t.Errorf("offlineGraceDays(%q) = %d, want %d", tier, got, want)
		}
	}
}

func TestCalculateGraceUntil_Boundaries(t *testing.T) {
	// Leap-year February: 2028-02-28 + 7d (free) crosses Feb 29.
	expires := time.Date(2028, 2, 28, 12, 0, 0, 0, time.UTC)                                                               // fixed-date: leap-year grace arithmetic
	if got, want := calculateGraceUntil("free", expires), time.Date(2028, 3, 6, 12, 0, 0, 0, time.UTC); !got.Equal(want) { // fixed-date: leap-year grace arithmetic
		t.Errorf("free grace = %v, want %v", got, want)
	}
	// Year boundary with the enterprise window.
	expires = time.Date(2026, 12, 15, 0, 0, 0, 0, time.UTC)
	if got, want := calculateGraceUntil("enterprise", expires), time.Date(2027, 2, 13, 0, 0, 0, 0, time.UTC); !got.Equal(want) { // fixed-date: year-boundary grace arithmetic
		t.Errorf("enterprise grace = %v, want %v", got, want)
	}
	// Grace is always strictly after expiry, even for unknown tiers.
	if got := calculateGraceUntil("unknown", expires); !got.After(expires) {
		t.Errorf("unknown-tier grace %v not after expiry %v", got, expires)
	}
}

func TestCalculateExpiry_TierDurations(t *testing.T) {
	before := time.Now().UTC()
	cases := map[string]int{ // years
		"free": 100, "plus": 1, "pro": 1, "premium": 1,
		"enterprise": 3, "unknown": 1, "": 1,
	}
	for tier, years := range cases {
		got := calculateExpiry(tier)
		lo := before.AddDate(years, 0, 0).Add(-time.Minute)
		hi := time.Now().UTC().AddDate(years, 0, 0).Add(time.Minute)
		if got.Before(lo) || got.After(hi) {
			t.Errorf("calculateExpiry(%q) = %v, want ~%d year(s) out [%v, %v]", tier, got, years, lo, hi)
		}
	}
}
