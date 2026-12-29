package main

// Coverage slice B (web_exchange.go): mint must draw entropy through
// the shared randRead seam (web_otp.go) like every other token/code
// minter, so a dead entropy source fails the mint instead of issuing
// a predictable code — and the issue handler must answer its uniform
// 500 without storing a code. The budget/touch ordering is pinned
// too: both are spent before mint is attempted, so a failed mint
// still costs one mint-budget unit and still refreshes the session.

import (
	"errors"
	"net/http"
	"strings"
	"testing"
	"time"
)

func TestExchangeStoreMint_EntropyFailureStoresNoCode(t *testing.T) {
	s := &exchangeStore{entries: make(map[string]*exchangeEntry), max: 2}
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })

	now := time.Now()
	code, err := s.mint("tenant-entropy", "", now, now.Add(time.Hour))
	if !errors.Is(err, errRandDown) {
		t.Fatalf("mint with dead entropy: err = %v, want the entropy failure", err)
	}
	if code != "" {
		t.Errorf("mint with dead entropy must return no code, got %q", code)
	}
	if len(s.entries) != 0 {
		t.Errorf("mint with dead entropy must store no code, got %d entries", len(s.entries))
	}
}

func TestExchangeIssue_EntropyFailure500NoCodeStoredBudgetAndTouchSpent(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-entropy-issue@test.com")

	// Park the session expiry close in so the handler's active-use
	// touch is observable: a successful touch extends it to the
	// sliding TTL, well past this parked value.
	parkedExpiry := time.Now().Add(time.Minute)
	webOtpStore.mu.Lock()
	sess, ok := webOtpStore.sessions[hashWebToken(token)]
	if !ok {
		webOtpStore.mu.Unlock()
		t.Fatal("seeded session missing")
	}
	sess.expiresAt = parkedExpiry
	webOtpStore.mu.Unlock()

	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("issue with dead entropy: expected 500, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "could not mint exchange code") {
		t.Errorf("expected uniform mint-failure error, got %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"code"`) {
		t.Errorf("500 must disclose no code, got %s", rec.Body.String())
	}

	// No code for this tenant may be stored by the failed mint.
	webExchangeStore.mu.Lock()
	stored := 0
	for _, entry := range webExchangeStore.entries {
		if entry.tenantID == tenantID {
			stored++
		}
	}
	webExchangeStore.mu.Unlock()
	if stored != 0 {
		t.Errorf("failed mint must store no code for the tenant, got %d", stored)
	}

	// Ordering pin: the per-tenant mint budget is spent before mint
	// is attempted, so the failed mint still costs one unit.
	exchangeIssueLimiter.mu.Lock()
	limiterEntry, limiterSeen := exchangeIssueLimiter.entries[tenantID]
	limiterCount := 0
	if limiterSeen {
		limiterCount = limiterEntry.count
	}
	exchangeIssueLimiter.mu.Unlock()
	if !limiterSeen || limiterCount != 1 {
		t.Errorf("failed mint must spend exactly one mint-budget unit, seen=%v count=%d", limiterSeen, limiterCount)
	}

	// Ordering pin: the active-use touch also runs before mint, so
	// the session expiry was extended despite the 500.
	webOtpStore.mu.Lock()
	sess, ok = webOtpStore.sessions[hashWebToken(token)]
	var expiryAfter time.Time
	if ok {
		expiryAfter = sess.expiresAt
	}
	webOtpStore.mu.Unlock()
	if !ok {
		t.Fatal("session must survive a failed mint")
	}
	if !expiryAfter.After(parkedExpiry) {
		t.Errorf("touch must extend session expiry past parked %v, got %v", parkedExpiry, expiryAfter)
	}
}
