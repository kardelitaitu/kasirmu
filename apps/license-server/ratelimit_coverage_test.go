package main

import (
	"net/http"
	"sync"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/tests"
)

// ── LICENSE_KEY_COOLDOWN padding ────────────────────────────────────

// TestParseCooldown_PaddedOverrideHonoured pins parity with the login
// lockout env parser (parseLoginLockoutDuration trims): an operator who
// writes LICENSE_KEY_COOLDOWN=" 30s " (env files and compose YAML make
// stray padding easy) declared a 30s cooldown. Before the trim, the
// padded value failed ParseDuration and silently fell back to the 15m
// default — a configuration that reads as applied but is not. A
// whitespace-only value is blank, i.e. unset, and padded disabling
// values stay refused.
func TestParseCooldown_PaddedOverrideHonoured(t *testing.T) {
	cases := []struct {
		value string
		want  time.Duration
	}{
		{" 30s ", 30 * time.Second},
		{"\t1m\n", time.Minute},
		{"   ", defaultKeyCooldown}, // blank is unset
		{" 0s ", defaultKeyCooldown},
		{" -15m ", defaultKeyCooldown},
		{" 10000h ", defaultKeyCooldown},
	}
	for _, c := range cases {
		t.Setenv("LICENSE_KEY_COOLDOWN", c.value)
		if got := parseCooldown(); got != c.want {
			t.Errorf("LICENSE_KEY_COOLDOWN=%q: parseCooldown() = %v, want %v", c.value, got, c.want)
		}
	}
}

// ── Client-IP canonicalization ──────────────────────────────────────

// TestNormalizeClientIP_CanonicalizesTextualVariants pins the rate-limit
// key to the address, not its spelling. Every limiter keys on the string
// normalizeClientIP returns, so a client whose forwarded entry rotates
// through equivalent spellings — expanded/uppercase IPv6, an IPv6 zone,
// a bracketed literal, or the IPv4-mapped form of its IPv4 address —
// must land in ONE bucket, not a fresh bucket per spelling.
func TestNormalizeClientIP_CanonicalizesTextualVariants(t *testing.T) {
	t.Setenv("LICENSE_CLIENTIP_MODE", "xff")
	cases := []struct {
		entry string
		want  string
	}{
		{"2001:0DB8:0000:0000:0000:0000:0000:0001", "2001:db8::1"},
		{"2001:DB8::1", "2001:db8::1"},
		{"2001:db8:0:0:0:0:0:1", "2001:db8::1"},
		{"[2001:db8::1]", "2001:db8::1"},
		{"2001:db8::1%eth0", "2001:db8::1"},
		{"fe80::1%eth0", "fe80::1"},
		{"fe80:0:0:0:0:0:0:1%en1", "fe80::1"},
		{"::ffff:203.0.113.7", "203.0.113.7"},
		{"::ffff:cb00:7107", "203.0.113.7"},
		{"[::ffff:203.0.113.7]", "203.0.113.7"},
		{"::1", "::1"},
		{"203.0.113.7", "203.0.113.7"},
	}
	for _, c := range cases {
		h := http.Header{}
		h.Set("X-Forwarded-For", c.entry)
		if got := normalizeClientIP(h, "127.0.0.1", 2); got != c.want {
			t.Errorf("XFF entry %q: got key %q, want canonical %q", c.entry, got, c.want)
		}
	}

	// The hop-correct position canonicalizes too, not just a clamped
	// single entry.
	h := http.Header{}
	h.Set("X-Forwarded-For", "::ffff:203.0.113.7, 10.0.0.2")
	if got := normalizeClientIP(h, "127.0.0.1", 2); got != "203.0.113.7" {
		t.Errorf("2-hop v4-mapped client: got %q, want 203.0.113.7", got)
	}

	// Behavioural pin: spelling rotation cannot mint fresh buckets.
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 2}
	for _, entry := range []string{"2001:db8::9", "2001:0DB8:0000:0000:0000:0000:0000:0009"} {
		hh := http.Header{}
		hh.Set("X-Forwarded-For", entry)
		if !rl.allow(normalizeClientIP(hh, "127.0.0.1", 2)) {
			t.Fatalf("allow for spelling %q refused inside budget", entry)
		}
	}
	hh := http.Header{}
	hh.Set("X-Forwarded-For", "[2001:db8::9%eth0]")
	if rl.allow(normalizeClientIP(hh, "127.0.0.1", 2)) {
		t.Error("third spelling of the same client got a fresh bucket")
	}
}

// TestNormalizeClientIP_CFModeCanonicalizes applies the same keying rule
// to CF-Connecting-IP: the edge spelling must not split the bucket.
func TestNormalizeClientIP_CFModeCanonicalizes(t *testing.T) {
	t.Setenv("LICENSE_CLIENTIP_MODE", "cf")
	for entry, want := range map[string]string{
		"::ffff:198.51.100.23": "198.51.100.23",
		"2001:0DB8::23":        "2001:db8::23",
		"[2001:db8::23]":       "2001:db8::23",
		"fe80::23%eth0":        "fe80::23",
	} {
		h := http.Header{}
		h.Set("CF-Connecting-IP", entry)
		h.Set("X-Forwarded-For", "203.0.113.7, 10.0.0.2")
		if got := normalizeClientIP(h, "127.0.0.1", 2); got != want {
			t.Errorf("CF-Connecting-IP %q: got %q, want canonical %q", entry, got, want)
		}
	}
}

// TestNormalizeClientIP_TrustedPeerZoneForms: a link-local proxy peer
// reported with its zone (or bracketed) is still the proxy stack.
func TestNormalizeClientIP_TrustedPeerZoneForms(t *testing.T) {
	t.Setenv("LICENSE_CLIENTIP_MODE", "xff")
	for _, peer := range []string{"fe80::5%eth0", "[fe80::5%eth0]", "[::ffff:127.0.0.1]"} {
		h := http.Header{}
		h.Set("X-Forwarded-For", "203.0.113.7, 10.0.0.2")
		if got := normalizeClientIP(h, peer, 2); got != "203.0.113.7" {
			t.Errorf("trusted peer %q: got %q, want 203.0.113.7", peer, got)
		}
	}
	// A zoned PUBLIC peer is still public: the zone must not launder it
	// into the trusted set.
	h := http.Header{}
	h.Set("X-Forwarded-For", "198.51.100.23, 10.0.0.2")
	if got := normalizeClientIP(h, "2001:db8::99%eth0", 2); got != "2001:db8::99%eth0" {
		t.Errorf("zoned public peer spoofed XFF: got %q, want the peer itself", got)
	}
}

func TestStripPort_EmptyAndBracketedIPv6(t *testing.T) {
	if got := stripPort(""); got != "" {
		t.Errorf("stripPort(\"\") = %q, want empty", got)
	}
	if got := stripPort("[2001:db8::1]:443"); got != "2001:db8::1" {
		t.Errorf("stripPort bracketed v6 = %q, want 2001:db8::1", got)
	}
	if got := stripPort("203.0.113.7:8080"); got != "203.0.113.7" {
		t.Errorf("stripPort v4:port = %q, want 203.0.113.7", got)
	}
}

// ── Tracker lifecycle / cooldown tiers ──────────────────────────────

func TestRateTrackers_CleanupLifecycleIdempotent(t *testing.T) {
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	rl.stop() // stop before start is a no-op
	rl.startCleanup()
	rl.startCleanup() // second start is a no-op, one goroutine
	rl.stop()
	rl.stop()

	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kf.stop()
	kf.startCleanup()
	kf.startCleanup()
	kf.stop()
	kf.stop()

	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lt.startCleanup()
	lt.startCleanup()
	close(lt.stopCh)
	// Give the sweeper goroutine a moment to observe the close.
	time.Sleep(20 * time.Millisecond)
}

func TestKeyFailureTracker_CalculateCooldownTiers(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	for attempts, want := range map[int]time.Duration{
		-3: 0, 0: 0, 1: 0, 2: 0,
		3: 15 * time.Second, 4: 30 * time.Second, 5: time.Minute,
		6: 2 * time.Minute, 7: 4 * time.Minute,
		8: 10 * time.Minute, 100: 10 * time.Minute,
	} {
		if got := kf.calculateCooldown(attempts); got != want {
			t.Errorf("calculateCooldown(%d) = %v, want %v", attempts, got, want)
		}
	}
	// An env-overridden cooldown replaces the tier ladder entirely.
	kf.cooldown = 42 * time.Second
	if got := kf.calculateCooldown(8); got != 42*time.Second {
		t.Errorf("overridden calculateCooldown(8) = %v, want 42s", got)
	}
}

// ── Persistence failure branches ────────────────────────────────────

func wave3TestApp(t *testing.T) *tests.TestApp {
	t.Helper()
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("create test app: %v", err)
	}
	t.Cleanup(app.Cleanup)
	return app
}

func wave3Exec(t *testing.T, app *tests.TestApp, query string) {
	t.Helper()
	if _, err := app.DB().NewQuery(query).Execute(); err != nil {
		t.Fatalf("exec %q: %v", query, err)
	}
}

// TestRateTrackers_AttachNilAndPersistWithoutDB: the in-memory-only mode
// (tests, warm-up) must be a clean no-op, never a panic.
func TestRateTrackers_AttachNilAndPersistWithoutDB(t *testing.T) {
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	rl.attachPersistence(nil)
	if err := rl.persistBucket("203.0.113.7", 4, time.Now()); err != nil {
		t.Errorf("persistBucket without db = %v, want nil", err)
	}
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kf.attachPersistence(nil)
	if err := kf.persistFailure("OZ-NODB-001", 1, time.Now(), time.Time{}); err != nil {
		t.Errorf("persistFailure without db = %v, want nil", err)
	}
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lt.attachPersistence(nil)
	if err := lt.persist("email:nodb@test.com", loginFailures{count: 1, lastAttempt: time.Now()}); err != nil {
		t.Errorf("login persist without db = %v, want nil", err)
	}
}

// TestRateTrackers_HydrateSkipsGarbageRows: rows a previous version (or a
// hand-edited DB) left with unparseable timestamps are skipped with a
// log line; valid rows beside them still hydrate.
func TestRateTrackers_HydrateSkipsGarbageRows(t *testing.T) {
	app := wave3TestApp(t)
	now := time.Now().UTC().Truncate(time.Second)
	rfc := now.Format(time.RFC3339)

	// IP buckets: one valid, one garbage last_fill.
	seed := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	seed.attachPersistence(app)
	wave3Exec(t, app, "INSERT INTO rate_limit_ip_buckets (ip, tokens, last_fill) VALUES ('203.0.113.1', 3, '"+rfc+"')")
	wave3Exec(t, app, "INSERT INTO rate_limit_ip_buckets (ip, tokens, last_fill) VALUES ('203.0.113.2', 0, 'not-a-time')")
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	rl.attachPersistence(app)
	if _, ok := rl.buckets["203.0.113.1"]; !ok {
		t.Error("valid IP bucket row did not hydrate")
	}
	if _, ok := rl.buckets["203.0.113.2"]; ok {
		t.Error("garbage last_fill row must be skipped, not hydrated")
	}

	// Key failures: valid with cooldown, garbage last_attempt, garbage
	// cooldown_until.
	kseed := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kseed.attachPersistence(app)
	until := now.Add(10 * time.Minute).Format(time.RFC3339)
	wave3Exec(t, app, "INSERT INTO rate_limit_key_failures (key, count, last_attempt, cooldown_until) VALUES ('OZ-HYD-OK', 3, '"+rfc+"', '"+until+"')")
	wave3Exec(t, app, "INSERT INTO rate_limit_key_failures (key, count, last_attempt, cooldown_until) VALUES ('OZ-HYD-BADLAST', 3, 'garbage', '"+until+"')")
	wave3Exec(t, app, "INSERT INTO rate_limit_key_failures (key, count, last_attempt, cooldown_until) VALUES ('OZ-HYD-BADCOOL', 3, '"+rfc+"', 'garbage')")
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kf.attachPersistence(app)
	if f, ok := kf.failures["OZ-HYD-OK"]; !ok || f.count != 3 || f.cooldownAt.IsZero() {
		t.Errorf("valid key-failure row with cooldown did not hydrate: %+v ok=%v", f, ok)
	}
	if _, ok := kf.failures["OZ-HYD-BADLAST"]; ok {
		t.Error("garbage last_attempt row must be skipped")
	}
	if _, ok := kf.failures["OZ-HYD-BADCOOL"]; ok {
		t.Error("garbage cooldown_until row must be skipped")
	}

	// Login lockouts: valid, garbage last_attempt, garbage
	// lockout_until, and an idle-decayed row.
	lseed := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lseed.attachPersistence(app)
	defer close(lseed.stopCh)
	stale := now.Add(-3 * time.Hour).Format(time.RFC3339)
	wave3Exec(t, app, "INSERT INTO rate_limit_login_lockouts (key, count, last_attempt, lockout_until) VALUES ('email:ok@test.com', 3, '"+rfc+"', '"+until+"')")
	wave3Exec(t, app, "INSERT INTO rate_limit_login_lockouts (key, count, last_attempt, lockout_until) VALUES ('email:badlast@test.com', 3, 'garbage', '"+until+"')")
	wave3Exec(t, app, "INSERT INTO rate_limit_login_lockouts (key, count, last_attempt, lockout_until) VALUES ('email:badlock@test.com', 3, '"+rfc+"', 'garbage')")
	wave3Exec(t, app, "INSERT INTO rate_limit_login_lockouts (key, count, last_attempt, lockout_until) VALUES ('email:stale@test.com', 2, '"+stale+"', '')")
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lt.attachPersistence(app)
	defer close(lt.stopCh)
	if _, ok := lt.entries["email:ok@test.com"]; !ok {
		t.Error("valid login lockout row did not hydrate")
	}
	for _, k := range []string{"email:badlast@test.com", "email:badlock@test.com", "email:stale@test.com"} {
		if _, ok := lt.entries[k]; ok {
			t.Errorf("row %q must be skipped at hydrate", k)
		}
	}
}

// TestRateTrackers_HydrateWrongSchemaDegrades: a table left by another
// schema version makes hydrate fail; attach logs and the tracker keeps
// working in-memory (the documented fallback), it does not crash boot.
func TestRateTrackers_HydrateWrongSchemaDegrades(t *testing.T) {
	app := wave3TestApp(t)
	wave3Exec(t, app, "CREATE TABLE rate_limit_ip_buckets (bogus TEXT)")
	wave3Exec(t, app, "CREATE TABLE rate_limit_key_failures (bogus TEXT)")
	wave3Exec(t, app, "CREATE TABLE rate_limit_login_lockouts (bogus TEXT)")

	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	rl.attachPersistence(app)
	if !rl.allow("203.0.113.7") {
		t.Error("allow must keep working in-memory when hydrate failed")
	}
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kf.attachPersistence(app)
	kf.recordFailure("OZ-SCHEMA-001")
	if _, ok := kf.failures["OZ-SCHEMA-001"]; !ok {
		t.Error("recordFailure must keep working in-memory when hydrate failed")
	}
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lt.attachPersistence(app)
	// Hydrate failed, so startCleanup was never reached on this path;
	// recordFailure still tracks in memory.
	lt.recordFailure("email:schema@test.com")
	if _, ok := lt.entries["email:schema@test.com"]; !ok {
		t.Error("login recordFailure must keep working in-memory when hydrate failed")
	}
}

// TestRateTrackers_HydrateScanTypeErrorDegrades: a row whose count/tokens
// cell holds non-numeric text (SQLite affinity permits it) fails Scan;
// hydrate reports the error and attach degrades instead of crashing.
func TestRateTrackers_HydrateScanTypeErrorDegrades(t *testing.T) {
	app := wave3TestApp(t)
	rfc := time.Now().UTC().Format(time.RFC3339)

	seed := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	seed.attachPersistence(app)
	wave3Exec(t, app, "INSERT INTO rate_limit_ip_buckets (ip, tokens, last_fill) VALUES ('203.0.113.3', 'abc', '"+rfc+"')")
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	rl.attachPersistence(app)
	if !rl.allow("203.0.113.4") {
		t.Error("allow must work after a hydrate scan failure")
	}

	kseed := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kseed.attachPersistence(app)
	wave3Exec(t, app, "INSERT INTO rate_limit_key_failures (key, count, last_attempt, cooldown_until) VALUES ('OZ-SCAN-001', 'abc', '"+rfc+"', '')")
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kf.attachPersistence(app)
	kf.recordFailure("OZ-SCAN-002")

	lseed := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lseed.attachPersistence(app)
	defer close(lseed.stopCh)
	wave3Exec(t, app, "INSERT INTO rate_limit_login_lockouts (key, count, last_attempt, lockout_until) VALUES ('email:scan@test.com', 'abc', '"+rfc+"', '')")
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lt.attachPersistence(app)
	lt.recordFailure("email:scan2@test.com")
}

// TestRateTrackers_PersistAndClearErrorsAreNonFatal: with the tables
// dropped under a live tracker (operator error, partial restore), the
// in-memory decision stays authoritative and clearKey still clears.
func TestRateTrackers_PersistAndClearErrorsAreNonFatal(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	app := wave3TestApp(t)

	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	rl.attachPersistence(app)
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kf.attachPersistence(app)
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lt.attachPersistence(app)
	defer close(lt.stopCh)

	wave3Exec(t, app, "DROP TABLE rate_limit_ip_buckets")
	wave3Exec(t, app, "DROP TABLE rate_limit_key_failures")
	wave3Exec(t, app, "DROP TABLE rate_limit_login_lockouts")

	if !rl.allow("203.0.113.7") {
		t.Error("allow must succeed in-memory when persist fails")
	}
	for range 3 {
		kf.recordFailure("OZ-DROP-001")
	}
	if blocked, _ := kf.isBlocked("OZ-DROP-001"); !blocked {
		t.Error("key must block in-memory when persist fails")
	}
	kf.clearKey("OZ-DROP-001")
	if blocked, _ := kf.isBlocked("OZ-DROP-001"); blocked {
		t.Error("clearKey must clear in-memory even when the DELETE fails")
	}
	for range 3 {
		lt.recordFailure("email:drop@test.com")
	}
	if locked, _ := lt.isLocked("email:drop@test.com"); !locked {
		t.Error("login key must lock in-memory when persist fails")
	}
	lt.clearKey("email:drop@test.com")
	if locked, _ := lt.isLocked("email:drop@test.com"); locked {
		t.Error("login clearKey must clear in-memory even when the DELETE fails")
	}
}

// ── Login lockout remainder ─────────────────────────────────────────

func TestLoginLockout_IdleDecayResetsEscalation(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	const key = "email:idle@test.com"
	lt.entries[key] = &loginFailures{
		count:        9,
		lastAttempt:  time.Now().Add(-3 * time.Hour),
		lockoutUntil: time.Now().Add(-2 * time.Hour),
	}
	if locked, _ := lt.isLocked(key); locked {
		t.Fatal("idle-decayed entry must not lock")
	}
	if _, ok := lt.entries[key]; ok {
		t.Fatal("idle-decayed entry must be deleted")
	}
	// The next failure starts a fresh consecutive count.
	if got := lt.recordFailure(key); got != loginLockout(1) {
		t.Errorf("recordFailure after decay = %v, want fresh-count %v", got, loginLockout(1))
	}
}

func TestLoginLockout_SweepKeepsFreshAndRunningLockouts(t *testing.T) {
	now := time.Now()
	lt := &loginLockoutTracker{entries: map[string]*loginFailures{
		"email:stale@test.com":   {count: 2, lastAttempt: now.Add(-2 * time.Hour)},
		"email:fresh@test.com":   {count: 2, lastAttempt: now},
		"email:running@test.com": {count: 9, lastAttempt: now.Add(-3 * time.Hour), lockoutUntil: now.Add(time.Hour)},
		"email:expired@test.com": {count: 9, lastAttempt: now.Add(-3 * time.Hour), lockoutUntil: now.Add(-2 * time.Hour)},
		"email:served@test.com":  {count: 9, lastAttempt: now.Add(-3 * time.Hour), lockoutUntil: now.Add(-time.Minute)},
	}}
	lt.sweep()
	for _, k := range []string{"email:stale@test.com", "email:expired@test.com"} {
		if _, ok := lt.entries[k]; ok {
			t.Errorf("sweep kept idle-decayed %q", k)
		}
	}
	// A running lockout, a fresh entry, and one whose cooldown only just
	// expired (escalation count must survive) all stay.
	for _, k := range []string{"email:fresh@test.com", "email:running@test.com", "email:served@test.com"} {
		if _, ok := lt.entries[k]; !ok {
			t.Errorf("sweep deleted live entry %q", k)
		}
	}
}

// TestLoginLockout_DisabledOnlyByExactOne: the off switch is exact.
// Anything else — padding, "true", "0" — leaves the defence on
// (fail-safe direction for a brute-force control).
func TestLoginLockout_DisabledOnlyByExactOne(t *testing.T) {
	for _, v := range []string{"", "0", "true", " 1", "1 ", "yes"} {
		t.Setenv("LOGIN_LOCKOUT_DISABLED", v)
		if loginLockoutDisabled() {
			t.Errorf("LOGIN_LOCKOUT_DISABLED=%q must not disable the lockout", v)
		}
	}
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "1")
	if !loginLockoutDisabled() {
		t.Fatal("LOGIN_LOCKOUT_DISABLED=1 must disable")
	}
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	const key = "email:disabled@test.com"
	if locked, _ := lt.reserveAttempt(key); locked {
		t.Error("reserveAttempt must pass while disabled")
	}
	if got := lt.recordFailure(key); got != 0 {
		t.Errorf("recordFailure while disabled = %v, want 0", got)
	}
	if locked, _ := lt.isLocked(key); locked {
		t.Error("isLocked must pass while disabled")
	}
	if len(lt.entries) != 0 {
		t.Error("disabled lockout must not accumulate entries")
	}
}

// TestLoginLockout_ReserveAttemptExactlyOneWinner: a parallel burst on
// one identity admits exactly one attempt inside the minimum gap.
func TestLoginLockout_ReserveAttemptExactlyOneWinner(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	const key = "email:burst@test.com"
	const n = 32
	var wg sync.WaitGroup
	var mu sync.Mutex
	passed := 0
	start := make(chan struct{})
	for range n {
		wg.Add(1)
		go func() {
			defer wg.Done()
			<-start
			if locked, _ := lt.reserveAttempt(key); !locked {
				mu.Lock()
				passed++
				mu.Unlock()
			}
		}()
	}
	close(start)
	wg.Wait()
	if passed != 1 {
		t.Errorf("parallel reserveAttempt admitted %d attempts, want exactly 1", passed)
	}
}

func TestDescribeLoginLockout(t *testing.T) {
	if got := describeLoginLockout(0); got == "" {
		t.Error("describeLoginLockout(0) must still give a wait message")
	}
	if got := describeLoginLockout(-5); got == "" {
		t.Error("describeLoginLockout(-5) must still give a wait message")
	}
	if got := describeLoginLockout(42); got != "too many failed attempts — try again in 42 seconds" {
		t.Errorf("describeLoginLockout(42) = %q", got)
	}
}

// TestRateTrackers_ClosedDBAttachAndClearDoNotPanic: attach/clear against
// a closed SQLite (restart race) degrade to in-memory mode per the
// attachPersistence contract, matching persist's recover.
func TestRateTrackers_ClosedDBAttachAndClearDoNotPanic(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("create test app: %v", err)
	}
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	lt := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	rl.attachPersistence(app)
	kf.attachPersistence(app)
	lt.attachPersistence(app)
	defer close(lt.stopCh)
	kf.recordFailure("OZ-CLOSED-001")
	lt.recordFailure("email:closed@test.com")

	app.Cleanup()

	// Fresh trackers attaching to the closed DB.
	rl2 := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 5}
	rl2.attachPersistence(app)
	if !rl2.allow("203.0.113.7") {
		t.Error("allow must work in-memory after closed-DB attach")
	}
	kf2 := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: defaultKeyCooldown}
	kf2.attachPersistence(app)
	kf2.recordFailure("OZ-CLOSED-002")
	lt2 := &loginLockoutTracker{entries: make(map[string]*loginFailures)}
	lt2.attachPersistence(app)
	lt2.recordFailure("email:closed2@test.com")

	// Clear against the closed DB still clears in memory.
	kf.clearKey("OZ-CLOSED-001")
	if _, ok := kf.failures["OZ-CLOSED-001"]; ok {
		t.Error("clearKey must clear in-memory when the DB is closed")
	}
	lt.clearKey("email:closed@test.com")
	if _, ok := lt.entries["email:closed@test.com"]; ok {
		t.Error("login clearKey must clear in-memory when the DB is closed")
	}
	// Direct persist against the closed DB recovers to nil/error, never
	// a panic escaping into the request path.
	_ = lt.persist("email:closed@test.com", loginFailures{count: 3, lastAttempt: time.Now(), lockoutUntil: time.Now().Add(time.Minute)})
}
