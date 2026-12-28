package main

import (
	"testing"
	"time"
)

// TestParseCooldown_RefusesDisablingOrAbsurdOverrides pins the bounds on
// LICENSE_KEY_COOLDOWN. A syntactically valid but non-positive value must
// never be honoured: cooldown 0 (or negative) puts cooldownAt in the
// past, so three failed attempts against a key never block and the
// per-key brute-force defence is silently off. An absurdly large value
// is refused for the opposite reason — one typo (15000m for 15m) would
// lock a legitimate key out for days. Short positive values stay
// honoured: shortening the cooldown for development/tests is the
// documented purpose of the override.
func TestParseCooldown_RefusesDisablingOrAbsurdOverrides(t *testing.T) {
	cases := []struct {
		value string
		want  time.Duration
	}{
		{"", defaultKeyCooldown},        // unset → default
		{"garbage", defaultKeyCooldown}, // unparseable → default
		{"0s", defaultKeyCooldown},      // zero never blocks
		{"-15m", defaultKeyCooldown},    // negative never blocks
		{"10000h", defaultKeyCooldown},  // absurd lockout
		{"24h1s", defaultKeyCooldown},   // just past the ceiling
		{"30ms", 30 * time.Millisecond}, // documented dev shortening
		{"15m", defaultKeyCooldown},     // explicit default honoured
		{"24h", 24 * time.Hour},         // ceiling honoured
	}
	for _, c := range cases {
		t.Setenv("LICENSE_KEY_COOLDOWN", c.value)
		if got := parseCooldown(); got != c.want {
			t.Errorf("LICENSE_KEY_COOLDOWN=%q: parseCooldown() = %v, want %v", c.value, got, c.want)
		}
	}

	// Behavioural pin: with a disabling override in the environment, a
	// tracker built from parseCooldown still blocks after maxAttempts.
	t.Setenv("LICENSE_KEY_COOLDOWN", "0s")
	kf := &keyFailureTracker{
		failures:    make(map[string]*keyFailures),
		maxAttempts: 3,
		cooldown:    parseCooldown(),
	}
	for range 3 {
		kf.recordFailure("OZ-COOL-ZERO-001")
	}
	if blocked, _ := kf.isBlocked("OZ-COOL-ZERO-001"); !blocked {
		t.Error("LICENSE_KEY_COOLDOWN=0s must not disable the per-key block")
	}
}
