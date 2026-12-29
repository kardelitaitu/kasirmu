package main

// Coverage slice A (web_exchange.go): the full() expired sweep, the
// consume session-issuance failure arm (flipped by slice 2 of the
// validate-before-burn hardening: the failure no longer burns the
// code), and tenant isolation of the
// successor session. The issue store-full race arm in
// handleExchangeIssue (mint returning errExchangeStoreFull after the
// full() peek passed) is deliberately left uncovered: reaching it
// needs a concurrent fill between peek and mint, and the same 503
// shape is already pinned by the full() peek path.

import (
	"encoding/hex"
	"encoding/json"
	"net/http"
	"strings"
	"testing"
	"time"
)

// full() is the issue handler's ceiling peek: expired codes sitting at
// the ceiling must be dropped by the peek itself, so a store whose
// only occupants have expired reports not-full instead of refusing
// mints until the slower background sweep ticks.
func TestExchangeStoreFull_ExpiredAtCeilingDropsAndReportsNotFull(t *testing.T) {
	now := time.Now()
	s := &exchangeStore{entries: map[string]*exchangeEntry{
		"expired": {tenantID: "t1", expiresAt: now.Add(-time.Second)},
		"live":    {tenantID: "t2", expiresAt: now.Add(time.Minute)},
	}, max: 2}

	if s.full() {
		t.Fatal("store at ceiling with an expired entry must report not-full after dropping it")
	}
	if _, ok := s.entries["expired"]; ok {
		t.Error("full() must drop the expired entry it swept")
	}
	if _, ok := s.entries["live"]; !ok {
		t.Error("full() must keep the live entry")
	}
	if len(s.entries) != 1 {
		t.Errorf("expected exactly the live entry to remain, got %d entries", len(s.entries))
	}
}

// When session-token generation fails (dead entropy source), consume
// must answer the uniform 500, issue no session, and NOT burn the
// code: validation and token generation run before the atomic take,
// so once entropy recovers the same code retries into a session —
// and only that successful take spends it.
func TestExchangeConsume_SessionIssuanceFailureDoesNotBurnCode(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-entropy-consume@test.com")

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	var minted struct {
		Code string `json:"code"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &minted); err != nil || minted.Code == "" {
		t.Fatalf("mint failed: %v %s", err, rec.Body.String())
	}

	webOtpStore.mu.Lock()
	sessionsBefore := len(webOtpStore.sessions)
	webOtpStore.mu.Unlock()

	origRandRead := randRead
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })

	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+minted.Code+`"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("consume with dead entropy: expected 500, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "could not start a session") {
		t.Errorf("expected uniform session-issuance error, got %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"token"`) || strings.Contains(rec.Body.String(), tenantID) {
		t.Errorf("500 must disclose no token or tenant, got %s", rec.Body.String())
	}

	webOtpStore.mu.Lock()
	sessionsAfter := len(webOtpStore.sessions)
	webOtpStore.mu.Unlock()
	if sessionsAfter != sessionsBefore {
		t.Errorf("failed issuance must store no session: before %d, after %d", sessionsBefore, sessionsAfter)
	}

	// Entropy recovers inside the code TTL: the same code must retry
	// into a session, because the 500 refusal never took it.
	randRead = origRandRead
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+minted.Code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("retry after entropy recovery: expected 200 (code not burned), got %d: %s", rec.Code, rec.Body.String())
	}
	var issued struct {
		Token string `json:"token"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &issued); err != nil || issued.Token == "" {
		t.Fatalf("expected a session token, got %s err %v", rec.Body.String(), err)
	}
	if got := webOtpStore.getSession(hashWebToken(issued.Token)); got != tenantID {
		t.Errorf("retry session resolves to %q, want %q", got, tenantID)
	}

	webOtpStore.mu.Lock()
	sessionsAfterRetry := len(webOtpStore.sessions)
	webOtpStore.mu.Unlock()
	if sessionsAfterRetry != sessionsBefore+1 {
		t.Errorf("exactly one session after retry: before %d, after %d", sessionsBefore, sessionsAfterRetry)
	}

	// The successful take spent the code: replay is the uniform 401.
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+minted.Code+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("replay after successful retry: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid or expired code") {
		t.Errorf("expected uniform invalid-or-expired error, got %s", rec.Body.String())
	}
}

// A code is bound to the tenant whose session minted it: consuming
// tenant A's code yields a session resolving to A and never to B
// (and vice versa), and the code itself is 24 CSPRNG bytes rendered
// as exactly 48 hex characters.
func TestExchangeConsume_TenantIsolationAndCodeShape(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantA, tokenA := seedDashboardTenant(t, app, "exchange-isolation-a@test.com")
	tenantB, _ := seedDashboardTenant(t, app, "exchange-isolation-b@test.com")
	// seedDashboardTenant issues the same fixture token for every
	// tenant, so seeding B rebound that token to B. Rebind it to A
	// and give B its own session token.
	webOtpStore.createSession(hashWebToken(tokenA), tenantA)
	tokenB := "exchange-isolation-b-session-token"
	webOtpStore.createSession(hashWebToken(tokenB), tenantB)

	issue := func(token string) string {
		t.Helper()
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
		if rec.Code != http.StatusOK {
			t.Fatalf("issue: expected 200, got %d: %s", rec.Code, rec.Body.String())
		}
		var body struct {
			Code string `json:"code"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil || body.Code == "" {
			t.Fatalf("issue: bad body %q err %v", rec.Body.String(), err)
		}
		if len(body.Code) != 48 {
			t.Fatalf("exchange code must be exactly 48 chars, got %d (%q)", len(body.Code), body.Code)
		}
		raw, err := hex.DecodeString(body.Code)
		if err != nil || len(raw) != 24 {
			t.Fatalf("exchange code must be 48 hex chars (24 bytes), got %q err %v", body.Code, err)
		}
		return body.Code
	}
	consume := func(code string) string {
		t.Helper()
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
		if rec.Code != http.StatusOK {
			t.Fatalf("consume: expected 200, got %d: %s", rec.Code, rec.Body.String())
		}
		var body struct {
			Token string `json:"token"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil || body.Token == "" {
			t.Fatalf("consume: bad body %q err %v", rec.Body.String(), err)
		}
		return body.Token
	}

	codeA := issue(tokenA)
	codeB := issue(tokenB)
	if codeA == codeB {
		t.Fatal("codes minted for different tenants must differ")
	}

	sessionA := consume(codeA)
	if got := webOtpStore.getSession(hashWebToken(sessionA)); got != tenantA {
		t.Errorf("session from tenant A's code resolves to %q, want tenant A %q (never B %q)", got, tenantA, tenantB)
	}
	sessionB := consume(codeB)
	if got := webOtpStore.getSession(hashWebToken(sessionB)); got != tenantB {
		t.Errorf("session from tenant B's code resolves to %q, want tenant B %q (never A %q)", got, tenantB, tenantA)
	}
	if sessionA == sessionB {
		t.Error("successor sessions for different tenants must differ")
	}
}
