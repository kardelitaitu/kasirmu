package main

// Tests for the escalating brute-force login lockout (login_lockout.go):
// the cooldown formula, lockout/clear behavior, and per-key independence.

import (
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/tests"
)

func TestLoginLockout_Formula(t *testing.T) {
	cases := []struct {
		failures int
		want     time.Duration
	}{
		{0, 5 * time.Second},                   // floor even at 0
		{1, 5 * time.Second},                   // 1st failure → 5s
		{2, 5 * time.Second},                   // 2nd failure → 5s
		{3, 35 * time.Second},                  // 3rd → +30s → 35s
		{4, 65 * time.Second},                  // 4th → +60s → 65s
		{5, 95 * time.Second},                  // 5th → +90s → 95s
		{10, 5*time.Second + 8*30*time.Second}, // 10th → 5 + 8×30 = 245s
		{32, 15 * time.Minute},                 // capped at 15 min
		{100, 15 * time.Minute},                // stays capped
	}
	for _, c := range cases {
		got := loginLockout(c.failures)
		if got != c.want {
			t.Errorf("loginLockout(%d) = %v, want %v", c.failures, got, c.want)
		}
	}
}

func TestLoginLockout_Cap(t *testing.T) {
	if loginLockout(32) != 15*time.Minute {
		t.Error("expected cap at 15 minutes for 32 failures")
	}
	if loginLockout(1000) != 15*time.Minute {
		t.Error("expected cap to hold for very large failure counts")
	}
}

func TestLoginLockout_LockoutThenClear(t *testing.T) {
	tracker := loginLockoutTrackerInst
	tracker.clearKey("email:lockout@test.com")

	// 3 failures → locked.
	for i := 0; i < 3; i++ {
		tracker.recordFailure("email:lockout@test.com")
	}
	locked, remaining := tracker.isLocked("email:lockout@test.com")
	if !locked {
		t.Fatal("expected locked after 3 failures")
	}
	if remaining <= 0 || remaining > 15*time.Minute {
		t.Errorf("unexpected remaining lockout: %v", remaining)
	}

	// Clear on success.
	tracker.clearKey("email:lockout@test.com")
	locked, _ = tracker.isLocked("email:lockout@test.com")
	if locked {
		t.Error("expected unlocked after clear")
	}
}

func TestLoginLockout_MinimumGap(t *testing.T) {
	tracker := loginLockoutTrackerInst
	tracker.clearKey("email:gap@test.com")

	// Two rapid failures still enforce the 5s minimum gap even below
	// the escalation threshold.
	tracker.recordFailure("email:gap@test.com")
	locked, remaining := tracker.isLocked("email:gap@test.com")
	if !locked {
		t.Error("expected the 5s minimum gap to lock an immediate retry")
	}
	if remaining > 5*time.Second {
		t.Errorf("expected gap ≤ 5s, got %v", remaining)
	}
	tracker.clearKey("email:gap@test.com")
}

func TestLoginLockout_PerKeyIndependence(t *testing.T) {
	tracker := loginLockoutTrackerInst
	tracker.clearKey("email:a@test.com")
	tracker.clearKey("email:b@test.com")

	for i := 0; i < 3; i++ {
		tracker.recordFailure("email:a@test.com")
	}
	// Key b should NOT be locked by a's failures.
	locked, _ := tracker.isLocked("email:b@test.com")
	if locked {
		t.Error("key b should not be locked by key a's failures")
	}
	// Key a IS locked.
	locked, _ = tracker.isLocked("email:a@test.com")
	if !locked {
		t.Error("key a should be locked")
	}
	tracker.clearKey("email:a@test.com")
	tracker.clearKey("email:b@test.com")
}

func TestLoginLockout_CooldownEscalatesWithMoreFailures(t *testing.T) {
	tracker := loginLockoutTrackerInst
	tracker.clearKey("email:esc@test.com")

	for i := 0; i < 3; i++ {
		tracker.recordFailure("email:esc@test.com")
	}
	_, rem3 := tracker.isLocked("email:esc@test.com")

	// 5 failures → longer lockout than 3 failures.
	for i := 0; i < 2; i++ {
		tracker.recordFailure("email:esc@test.com")
	}
	_, rem5 := tracker.isLocked("email:esc@test.com")

	if rem5 <= rem3 {
		t.Errorf("expected lockout to escalate with more failures (3→%v, 5→%v)", rem3, rem5)
	}
	tracker.clearKey("email:esc@test.com")
}

// TestLoginLockout_PersistStaleSnapshotCannotWeakenLockout pins the
// restart-survival invariant for the escalating login lockout, mirroring
// the monotonic-UPSERT guards the sibling trackers in ratelimit.go
// already carry (TestRateLimiter_PersistBucket_MonotonicUnderConcurrentWrites,
// TestKeyFailureTracker_PersistFailure_MonotonicUnderConcurrentWrites).
//
// recordFailure releases the tracker mutex BEFORE persist, so under a
// parallel credential-guessing burst the SQLite writes can land out of
// order: a snapshot taken at count=2 (no lockout yet) can arrive after
// the count=5 snapshot that set the lockout. The persisted row must
// never regress to the weaker snapshot, or a restart/redeploy would
// hydrate count=2 with no lockout and hand the attacker a fresh budget.
func TestLoginLockout_PersistStaleSnapshotCannotWeakenLockout(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	t.Cleanup(app.Cleanup)

	tracker := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	tracker.attachPersistence(app)

	const key = "email:stale-snapshot@test.com"
	base := time.Now().UTC().Truncate(time.Second)
	strong := loginFailures{
		count:        5,
		lastAttempt:  base,
		lockoutUntil: base.Add(95 * time.Second),
	}
	stale := loginFailures{
		count:       2,
		lastAttempt: base.Add(-3 * time.Second),
		// No lockoutUntil: below the escalation threshold.
	}

	// The strong snapshot lands first, the stale one last — the exact
	// interleaving a concurrent burst can produce.
	if err := tracker.persist(key, strong); err != nil {
		t.Fatalf("persist strong snapshot: %v", err)
	}
	if err := tracker.persist(key, stale); err != nil {
		t.Fatalf("persist stale snapshot: %v", err)
	}

	rows, err := app.DB().NewQuery(
		"SELECT count, last_attempt, COALESCE(lockout_until, '') FROM rate_limit_login_lockouts WHERE key = {:key}",
	).Bind(map[string]any{"key": key}).Rows()
	if err != nil {
		t.Fatalf("query persisted row: %v", err)
	}
	if !rows.Next() {
		rows.Close()
		t.Fatal("expected persisted lockout row to exist")
	}
	var dbCount int
	var dbLastAttempt, dbLockoutUntil string
	if err := rows.Scan(&dbCount, &dbLastAttempt, &dbLockoutUntil); err != nil {
		rows.Close()
		t.Fatalf("scan persisted row: %v", err)
	}
	rows.Close()

	if dbCount != strong.count {
		t.Errorf("persisted count regressed to stale snapshot: got %d, want %d", dbCount, strong.count)
	}
	if want := strong.lastAttempt.Format(time.RFC3339); dbLastAttempt != want {
		t.Errorf("persisted last_attempt regressed to stale snapshot: got %q, want %q", dbLastAttempt, want)
	}
	if want := strong.lockoutUntil.Format(time.RFC3339); dbLockoutUntil != want {
		t.Errorf("persisted lockout_until regressed to stale snapshot: got %q, want %q", dbLockoutUntil, want)
	}

	// Restart survival: a fresh tracker hydrating from the same DB must
	// still see the key as locked.
	restarted := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	restarted.attachPersistence(app)
	locked, remaining := restarted.isLocked(key)
	if !locked {
		t.Fatal("expected lockout to survive restart after stale snapshot write")
	}
	if remaining <= 0 || remaining > 95*time.Second {
		t.Errorf("unexpected remaining lockout after restart: %v", remaining)
	}
}

// TestLoginLockout_EnvOverridesRefuseDisablingValues pins the env-override
// bounds: a syntactically valid but non-positive, sub-floor, or absurdly
// large LOGIN_LOCKOUT_MIN_GAP / LOGIN_LOCKOUT_MAX_COOLDOWN must refuse to
// the default (with a log line naming the var), never silently disable or
// weaken the lockout floor. Before the bound, "0s"/"-1s" were obeyed:
// min-gap 0 removed the attempt floor and max-cooldown 0 capped every
// escalating lockout to zero. Mirrors parseWebSessionTTL (positive +
// absolute cap, log-and-default) in web_otp.go.
func TestLoginLockout_EnvOverridesRefuseDisablingValues(t *testing.T) {
	minGapCases := []struct {
		value string
		want  time.Duration
	}{
		{"", loginMinGapDefault},         // unset → default
		{"garbage", loginMinGapDefault},  // unparseable → default
		{"0s", loginMinGapDefault},       // zero would remove the floor
		{"-1s", loginMinGapDefault},      // negative would remove the floor
		{"500ms", loginMinGapDefault},    // sub-second is no floor at all
		{"10000h", loginMinGapDefault},   // absurd: uncapped in isLocked
		{"1s", time.Second},              // lower bound is honoured
		{"10s", 10 * time.Second},        // legitimate tuning honoured
		{" 10s ", 10 * time.Second},      // surrounding space trimmed
		{"15m", loginMaxCooldownDefault}, // upper bound is honoured
	}
	for _, c := range minGapCases {
		t.Setenv("LOGIN_LOCKOUT_MIN_GAP", c.value)
		if got := loginMinGap(); got != c.want {
			t.Errorf("LOGIN_LOCKOUT_MIN_GAP=%q: loginMinGap() = %v, want %v", c.value, got, c.want)
		}
	}

	maxCooldownCases := []struct {
		value string
		want  time.Duration
	}{
		{"", loginMaxCooldownDefault}, // unset → default
		{"garbage", loginMaxCooldownDefault},
		{"0s", loginMaxCooldownDefault},   // zero caps every lockout to 0
		{"-15m", loginMaxCooldownDefault}, // negative caps below zero
		{"30s", loginMaxCooldownDefault},  // truncates escalation at birth
		{"10000h", loginMaxCooldownDefault},
		{"1m", time.Minute},       // lower bound is honoured
		{"30m", 30 * time.Minute}, // legitimate tuning honoured
		{"24h", 24 * time.Hour},   // upper bound is honoured
	}
	for _, c := range maxCooldownCases {
		t.Setenv("LOGIN_LOCKOUT_MAX_COOLDOWN", c.value)
		if got := loginMaxCooldown(); got != c.want {
			t.Errorf("LOGIN_LOCKOUT_MAX_COOLDOWN=%q: loginMaxCooldown() = %v, want %v", c.value, got, c.want)
		}
	}

	// End to end: disabling values on BOTH vars must not zero the formula.
	t.Setenv("LOGIN_LOCKOUT_MIN_GAP", "0s")
	t.Setenv("LOGIN_LOCKOUT_MAX_COOLDOWN", "0s")
	if got := loginLockout(100); got != loginMaxCooldownDefault {
		t.Errorf("loginLockout(100) with 0s overrides = %v, want default cap %v", got, loginMaxCooldownDefault)
	}
}

// TestLoginLockout_EscalationSurvivesLockoutExpiry pins the escalating
// scheme end to end: when a cooldown expires, the consecutive-failure
// count must survive so the NEXT failure escalates (35s -> 65s -> ...).
// Before this, lockoutUntil/sweep deleted the entry on expiry, so a
// sequential attacker only ever faced the 35s tier: 3 guesses, wait 35s,
// count reset, forever. The 65s+ tiers and the 15m cap were unreachable
// without a parallel burst.
func TestLoginLockout_EscalationSurvivesLockoutExpiry(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	tracker := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	const key = "email:escalate@test.com"

	for i := 0; i < 3; i++ {
		tracker.recordFailure(key)
	}
	if locked, _ := tracker.isLocked(key); !locked {
		t.Fatal("expected locked after 3 failures")
	}
	// Simulate the cooldown expiring (backdate past lockoutUntil, but
	// stay inside the idle-decay window).
	tracker.mu.Lock()
	f := tracker.entries[key]
	f.lockoutUntil = time.Now().Add(-time.Second)
	f.lastAttempt = time.Now().Add(-36 * time.Second)
	tracker.mu.Unlock()

	if locked, _ := tracker.isLocked(key); locked {
		t.Fatal("expected unlocked once the cooldown expired")
	}
	// The next failure is the 4th consecutive one: 65s tier, not a reset.
	tracker.recordFailure(key)
	locked, remaining := tracker.isLocked(key)
	if !locked {
		t.Fatal("expected locked after the 4th consecutive failure")
	}
	if remaining <= 35*time.Second {
		t.Errorf("4th consecutive failure must escalate past the 35s tier, remaining=%v", remaining)
	}
}

// TestLoginLockout_CheckReservesTheAttempt pins the minimum gap between
// ATTEMPTS, not just between recorded failures: the gate check itself
// must atomically reserve the attempt slot, or a parallel burst all
// passes checkLoginLockout before any failure is recorded and the 5s
// gap (and the escalation) is bypassed by concurrency alone.
func TestLoginLockout_CheckReservesTheAttempt(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	resetRateLimiters()
	const email = "parallel-burst@test.com"
	clearLoginLockout(email)
	t.Cleanup(func() { clearLoginLockout(email) })

	if locked, _ := checkLoginLockout(email); locked {
		t.Fatal("first attempt must pass the gate")
	}
	// A second attempt inside the minimum gap — with NO failure recorded
	// yet, exactly the parallel-burst interleaving — must be refused.
	if locked, retryAfter := checkLoginLockout(email); !locked || retryAfter <= 0 {
		t.Errorf("second attempt inside the minimum gap must be locked, locked=%v retryAfter=%d", locked, retryAfter)
	}
	// Case/whitespace variants are the same identity and share the slot.
	if locked, _ := checkLoginLockout("  Parallel-Burst@Test.com "); !locked {
		t.Error("case/whitespace variant must share the reserved attempt slot")
	}
}
