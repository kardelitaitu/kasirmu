package main

// Tests for the one-time session exchange flow (hardening F1, ADR #42):
// exchange-issue mints a short-lived single-use code for an authenticated
// session; exchange-consume turns that code back into a fresh session. The
// per-IP backstop on browser-origin consume calls is covered too.

import (
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// doJSONBrowser issues a request WITH a browser Origin header so the
// exchange-consume per-IP limiter is exercised (server-to-server calls are
// exempt by design — see exchangeConsumeLimiter).
func doJSONBrowser(mux http.Handler, method, path, origin, auth, body string) *httptest.ResponseRecorder {
	var reader *strings.Reader
	if body == "" {
		reader = strings.NewReader("")
	} else {
		reader = strings.NewReader(body)
	}
	req := httptest.NewRequest(method, path, reader)
	req.Header.Set("Origin", origin)
	if auth != "" {
		req.Header.Set("Authorization", auth)
	}
	if body != "" {
		req.Header.Set("Content-Type", "application/json")
	}
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	return rec
}

// ── exchange-issue ───────────────────────────────────────────────────

func TestExchangeIssue_RequiresSession(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "", "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 without a session, got %d", rec.Code)
	}
}

func TestExchangeIssue_MintsSingleUseCode(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "exchange@test.com")

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var body struct {
		Code      string `json:"code"`
		ExpiresIn int    `json:"expires_in"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if len(body.Code) < 32 {
		t.Errorf("expected a long one-time code, got %q (len %d)", body.Code, len(body.Code))
	}
	if body.ExpiresIn != int(exchangeTTL.Seconds()) {
		t.Errorf("expected expires_in %d, got %d", int(exchangeTTL.Seconds()), body.ExpiresIn)
	}
}

// ── exchange-consume ─────────────────────────────────────────────────

func TestExchangeConsume_TurnsCodeIntoSession(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "exchange-consume@test.com")

	// Mint a code.
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	var minted struct {
		Code string `json:"code"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &minted); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}

	// Consume it (browser-origin, so the limiter is checked but not hit).
	rec = doJSONBrowser(mux, http.MethodPost, "/api/v1/web/exchange-consume",
		"https://kasir.mu", "", `{"code":"`+minted.Code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	newToken, _ := body["token"].(string)
	if newToken == "" {
		t.Fatal("expected a fresh session token from exchange-consume")
	}
	// The new token must be a live session bound to the same tenant.
	tenantID := webOtpStore.getSession(hashWebToken(newToken))
	if tenantID == "" {
		t.Error("expected the consumed session to resolve to a tenant")
	}
}

func TestExchangeConsume_SingleUse(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "exchange-single@test.com")

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	var minted struct {
		Code string `json:"code"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &minted); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}

	// First consume succeeds.
	rec1 := doJSONBrowser(mux, http.MethodPost, "/api/v1/web/exchange-consume",
		"https://kasir.mu", "", `{"code":"`+minted.Code+`"}`)
	if rec1.Code != http.StatusOK {
		t.Fatalf("expected 200 on first consume, got %d", rec1.Code)
	}
	// Replaying the same code must fail — the code was deleted on read.
	rec2 := doJSONBrowser(mux, http.MethodPost, "/api/v1/web/exchange-consume",
		"https://kasir.mu", "", `{"code":"`+minted.Code+`"}`)
	if rec2.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 on replay, got %d", rec2.Code)
	}
}

func TestExchangeConsume_RateLimitsBrowserOrigin(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "exchange-ratelimit@test.com")

	// Mint a fresh code before each consume (single-use, so the limiter
	// must be the thing rejecting us — not a stale code).
	mint := func() string {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
		var b struct {
			Code string `json:"code"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &b); err != nil {
			t.Fatalf("mint failed: %v", err)
		}
		return b.Code
	}

	// Drain the budget with real codes; the per-IP limiter rejects the
	// (limit+1)th browser-origin call before the body is even decoded.
	var lastCode int
	for i := 0; i < exchangeConsumeMax+1; i++ {
		code := mint()
		rec := doJSONBrowser(mux, http.MethodPost, "/api/v1/web/exchange-consume",
			"https://kasir.mu", "", `{"code":"`+code+`"}`)
		lastCode = rec.Code
	}
	if lastCode != http.StatusTooManyRequests {
		t.Fatalf("expected 429 on the (limit+1)th browser-origin consume, got %d", lastCode)
	}
}

func TestExchangeConsume_ServerToServerExemptFromLimiter(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "exchange-s2s@test.com")

	// No Origin header = the Worker proxy path, which must NOT be throttled
	// by the per-IP backstop even beyond the browser budget. Codes are
	// minted directly in the store: this test pins the consume door's
	// exemption, and the issue door now has its own per-tenant mint
	// budget (TestExchangeIssue_PerTenantMintCap) that would refuse the
	// 21st same-tenant mint before consume is ever reached.
	for i := 0; i < exchangeConsumeMax+1; i++ {
		now := time.Now()
		code, err := webExchangeStore.mint(tenantID, "", now, now.Add(time.Hour))
		if err != nil {
			t.Fatalf("mint failed: %v", err)
		}
		recConsume := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
		if recConsume.Code != http.StatusOK {
			t.Fatalf("expected 200 on server-to-server consume %d, got %d", i, recConsume.Code)
		}
	}
}

func TestExchangeConsume_RefusesNonActiveTenant(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-suspended@test.com")

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	var minted struct {
		Code string `json:"code"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &minted); err != nil || minted.Code == "" {
		t.Fatalf("mint failed: %v %s", err, rec.Body.String())
	}

	// Suspended inside the code TTL: every other session-issuance door
	// (OTP verify, password login, desktop link) refuses a non-active
	// tenant, so exchange-consume must not mint a successor session.
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("find tenant: %v", err)
	}
	tenant.Set("status", "suspended")
	if err := app.Save(tenant); err != nil {
		t.Fatalf("suspend tenant: %v", err)
	}

	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+minted.Code+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for non-active tenant, got %d: %s", rec.Code, rec.Body.String())
	}
	// Uniform with unknown/expired code: no suspension oracle.
	if !strings.Contains(rec.Body.String(), "invalid or expired code") {
		t.Errorf("expected uniform invalid-or-expired error, got %s", rec.Body.String())
	}
}

func TestExchangeConsume_RefusesPastAbsoluteDeadline(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "exchange-absolute@test.com")

	// Code minted just before the originating login's absolute deadline,
	// consumed just after it (inside the 30s code TTL). The successor
	// would be stillborn — expires_at already past — yet the handler
	// would answer 200 with the tenant/license/subscription summaries.
	// The absolute cap must refuse the exchange instead.
	code, err := webExchangeStore.mint(tenantID, "",
		time.Now().Add(-webSessionAbsoluteLifetime),
		time.Now().Add(-time.Second))
	if err != nil {
		t.Fatalf("mint: %v", err)
	}
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 past absolute deadline, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid or expired code") {
		t.Errorf("expected uniform invalid-or-expired error, got %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"token"`) {
		t.Errorf("no token may be issued past the absolute deadline: %s", rec.Body.String())
	}
}

func TestExchangeIssue_RefusesDisallowedOriginAndUnknownSession(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "exchange-origin@test.com")

	rec := doJSONBrowser(mux, http.MethodPost, "/api/v1/web/exchange-issue",
		"https://evil.example", "Bearer "+token, "")
	if rec.Code != http.StatusForbidden {
		t.Fatalf("expected 403 for disallowed origin, got %d: %s", rec.Code, rec.Body.String())
	}

	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue",
		"Bearer 0000000000000000000000000000000000000000000000000000000000000000", "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for unknown session, got %d: %s", rec.Code, rec.Body.String())
	}
	if rec.Header().Get("WWW-Authenticate") == "" {
		t.Error("expected WWW-Authenticate challenge on 401")
	}
}

func TestExchangeConsume_RefusalArms(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-refusals@test.com")

	cases := []struct {
		name string
		body string
		want int
	}{
		{"malformed JSON", `{"code":`, http.StatusBadRequest},
		{"blank code", `{"code":"   "}`, http.StatusBadRequest},
		{"short code", `{"code":"` + strings.Repeat("a", 31) + `"}`, http.StatusBadRequest},
		{"unknown code", `{"code":"` + strings.Repeat("b", 48) + `"}`, http.StatusUnauthorized},
		{"oversized body", `{"code":"` + strings.Repeat("c", 20*1024) + `"}`, http.StatusBadRequest},
	}
	for _, tc := range cases {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", tc.body)
		if rec.Code != tc.want {
			t.Errorf("%s: expected %d, got %d: %s", tc.name, tc.want, rec.Code, rec.Body.String())
		}
		if tc.want == http.StatusUnauthorized &&
			!strings.Contains(rec.Body.String(), "invalid or expired code") {
			t.Errorf("%s: expected uniform error, got %s", tc.name, rec.Body.String())
		}
	}

	// Expired code: same uniform 401 as unknown.
	expired, err := webExchangeStore.mint(tenantID, "", time.Now(), time.Now().Add(time.Hour))
	if err != nil {
		t.Fatalf("mint: %v", err)
	}
	webExchangeStore.mu.Lock()
	webExchangeStore.entries[hashExchangeCode(expired)].expiresAt = time.Now().Add(-time.Second)
	webExchangeStore.mu.Unlock()
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+expired+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("expired code: expected 401, got %d", rec.Code)
	}

	// Code bound to a tenant that no longer exists: same uniform 401.
	orphan, err := webExchangeStore.mint("no-such-tenant", "", time.Now(), time.Now().Add(time.Hour))
	if err != nil {
		t.Fatalf("mint: %v", err)
	}
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+orphan+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("missing tenant: expected 401, got %d", rec.Code)
	}

	// Disallowed origin refuses BEFORE the code is spent: the same code
	// still consumes successfully afterwards.
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	var minted struct {
		Code string `json:"code"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &minted); err != nil || minted.Code == "" {
		t.Fatalf("mint failed: %v %s", err, rec.Body.String())
	}
	rec = doJSONBrowser(mux, http.MethodPost, "/api/v1/web/exchange-consume",
		"https://evil.example", "", `{"code":"`+minted.Code+`"}`)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("expected 403 for disallowed origin, got %d", rec.Code)
	}
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+minted.Code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("origin refusal must not burn the code, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestExchangeStoreSweep_RemovesOnlyExpired(t *testing.T) {
	s := &exchangeStore{entries: map[string]*exchangeEntry{
		"expired": {tenantID: "t1", expiresAt: time.Now().Add(-time.Second)},
		"live":    {tenantID: "t2", expiresAt: time.Now().Add(time.Minute)},
	}}
	s.sweep()
	if _, ok := s.entries["expired"]; ok {
		t.Error("expired entry must be swept")
	}
	if _, ok := s.entries["live"]; !ok {
		t.Error("live entry must survive the sweep")
	}
}

func TestExchangeIssue_PerTenantMintCap(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-cap@test.com")
	otherTenantID, _ := seedDashboardTenant(t, app, "exchange-cap-other@test.com")
	// seedDashboardTenant issues the same fixture token for every
	// tenant, so seeding the second tenant rebinds that token to it.
	// Rebind the fixture token to the first tenant and give the
	// second tenant its own session token.
	webOtpStore.createSession(hashWebToken(token), tenantID)
	otherToken := "exchange-cap-other-session-token"
	webOtpStore.createSession(hashWebToken(otherToken), otherTenantID)

	// Unauthenticated attempts must not burn the tenant's mint budget:
	// the budget key is derived from the validated session, so spraying
	// bad bearers cannot lock the legitimate tenant out.
	for i := 0; i < 25; i++ {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer not-a-session", "")
		if rec.Code != http.StatusUnauthorized {
			t.Fatalf("bad bearer attempt %d: expected 401, got %d", i, rec.Code)
		}
	}

	// The mint budget mirrors the exchange-consume budget (20 per
	// 15 minutes): the legitimate flow mints one code per login
	// redirect, so 20 is generous retry headroom, and an authenticated
	// loop cannot mint codes (and, via consume, successor sessions)
	// without bound.
	codes := make(map[string]bool)
	var firstCode string
	for i := 0; i < 20; i++ {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
		if rec.Code != http.StatusOK {
			t.Fatalf("mint %d within budget: expected 200, got %d: %s", i, rec.Code, rec.Body.String())
		}
		var body struct {
			Code string `json:"code"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil || body.Code == "" {
			t.Fatalf("mint %d: bad body %q err %v", i, rec.Body.String(), err)
		}
		if codes[body.Code] {
			t.Fatalf("mint %d: duplicate code issued", i)
		}
		codes[body.Code] = true
		if i == 0 {
			firstCode = body.Code
		}
	}

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("mint past budget: expected 429, got %d: %s", rec.Code, rec.Body.String())
	}

	// The cap is per tenant: another tenant's mint is unaffected.
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+otherToken, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("other tenant mint: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}

	// Refusal must not burn codes already minted: the first code still
	// consumes into a session after the cap is hit.
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+firstCode+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("consume pre-cap code: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestExchangeIssue_StoreCeilingRefusesWithoutBurningBudget(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "exchange-ceiling@test.com")

	// Fill the pending-code store to a one-code ceiling with a live
	// code, mirroring the desktop-link/pairing ceilings.
	webExchangeStore.mu.Lock()
	webExchangeStore.max = 1
	webExchangeStore.entries["live-code"] = &exchangeEntry{
		tenantID:  "someone-else",
		expiresAt: time.Now().Add(time.Minute),
	}
	webExchangeStore.mu.Unlock()
	defer func() {
		webExchangeStore.mu.Lock()
		webExchangeStore.max = exchangeMaxCodes
		webExchangeStore.entries = make(map[string]*exchangeEntry)
		webExchangeStore.mu.Unlock()
	}()

	// More refusals than the whole mint budget: a full store must
	// refuse before the per-tenant budget is spent, so retries
	// during the 30s TTL window cannot lock the tenant out for the
	// rest of the budget window.
	for i := 0; i < 25; i++ {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
		if rec.Code != http.StatusServiceUnavailable {
			t.Fatalf("full-store mint %d: expected 503, got %d: %s", i, rec.Code, rec.Body.String())
		}
	}

	webExchangeStore.mu.Lock()
	delete(webExchangeStore.entries, "live-code")
	webExchangeStore.mu.Unlock()

	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("mint after store drains: expected 200 (budget unburned), got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestExchangeStoreMint_CeilingAndExpiredSweep(t *testing.T) {
	// A store built without a ceiling fails closed at the production
	// bound instead of minting without limit.
	if got := (&exchangeStore{}).ceiling(); got != exchangeMaxCodes {
		t.Fatalf("default ceiling: expected %d, got %d", exchangeMaxCodes, got)
	}
	s := &exchangeStore{entries: make(map[string]*exchangeEntry), max: 2}
	now := time.Now()
	first, err := s.mint("t1", "", now, now.Add(time.Hour))
	if err != nil || first == "" {
		t.Fatalf("first mint: code %q err %v", first, err)
	}
	second, err := s.mint("t1", "", now, now.Add(time.Hour))
	if err != nil || second == "" || second == first {
		t.Fatalf("second mint: code %q err %v", second, err)
	}
	if _, err := s.mint("t1", "", now, now.Add(time.Hour)); err != errExchangeStoreFull {
		t.Fatalf("mint at ceiling: expected errExchangeStoreFull, got %v", err)
	}
	if !s.full() {
		t.Fatal("store at ceiling must report full")
	}

	// Expired codes are swept on insert, so they never wedge the
	// ceiling past their TTL even though the background sweep ticks
	// slower than the TTL.
	s.mu.Lock()
	s.entries[hashExchangeCode(first)].expiresAt = now.Add(-time.Second)
	s.mu.Unlock()
	third, err := s.mint("t1", "", now, now.Add(time.Hour))
	if err != nil || third == "" {
		t.Fatalf("mint after expiry: code %q err %v", third, err)
	}
	if _, ok := s.entries[hashExchangeCode(first)]; ok {
		t.Error("expired entry must be swept on insert")
	}
	if _, ok := s.entries[hashExchangeCode(second)]; !ok {
		t.Error("live entry must survive the insert sweep")
	}
}

// ── code-at-rest hashing + origin-session binding ────────────────────

// A memory dump of the pending-code store must never expose a usable
// code: entries are keyed by the code's SHA-256 hash, never plaintext,
// while consume by the plaintext code still works exactly once.
func TestExchangeStore_KeysAreHashesNotPlaintextCodes(t *testing.T) {
	s := &exchangeStore{entries: make(map[string]*exchangeEntry), max: 2}
	now := time.Now()
	code, err := s.mint("t-hash", "", now, now.Add(time.Hour))
	if err != nil || code == "" {
		t.Fatalf("mint: code %q err %v", code, err)
	}
	if _, ok := s.entries[code]; ok {
		t.Error("store must not key entries by the plaintext code")
	}
	if len(s.entries) != 1 {
		t.Fatalf("expected exactly one stored entry, got %d", len(s.entries))
	}
	for key := range s.entries {
		if key == code {
			t.Error("stored key must not be the plaintext code")
		}
		raw, err := hex.DecodeString(key)
		if err != nil || len(raw) != 32 {
			t.Errorf("stored key must be a SHA-256 hex digest (64 chars), got %q err %v", key, err)
		}
	}
	entry := s.consume(code)
	if entry == nil || entry.tenantID != "t-hash" {
		t.Fatalf("consume by plaintext code must return the entry, got %+v", entry)
	}
	if s.consume(code) != nil {
		t.Error("code must stay single-use after hashed storage")
	}
}

// issueExchangeCode mints a code through the authenticated issue door.
func issueExchangeCode(t *testing.T, mux http.Handler, token string) string {
	t.Helper()
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
	var minted struct {
		Code string `json:"code"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &minted); err != nil || minted.Code == "" {
		t.Fatalf("mint failed: %v %s", err, rec.Body.String())
	}
	return minted.Code
}

// A code minted from a session must die with that session: after
// logout (session deleted) or session expiry inside the 30s TTL,
// consume is the uniform 401 and issues no token. Sibling codes from
// the same origin die too (liveness is checked per consume).
func TestExchangeConsume_RefusesAfterOriginSessionGone(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-origin-gone@test.com")

	code := issueExchangeCode(t, mux, token)
	sibling := issueExchangeCode(t, mux, token)

	// Logout: the originating session is deleted.
	webOtpStore.deleteSession(hashWebToken(token))

	for _, c := range []string{code, sibling} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+c+`"}`)
		if rec.Code != http.StatusUnauthorized {
			t.Fatalf("consume after origin logout: expected 401, got %d: %s", rec.Code, rec.Body.String())
		}
		if !strings.Contains(rec.Body.String(), "invalid or expired code") {
			t.Errorf("expected uniform invalid-or-expired error, got %s", rec.Body.String())
		}
		if strings.Contains(rec.Body.String(), `"token"`) {
			t.Errorf("no token may be issued after origin logout: %s", rec.Body.String())
		}
	}

	// Origin session present but expired inside the code TTL: same 401.
	webOtpStore.createSession(hashWebToken(token), tenantID)
	expiredOriginCode := issueExchangeCode(t, mux, token)
	webOtpStore.mu.Lock()
	if sess, ok := webOtpStore.sessions[hashWebToken(token)]; ok {
		sess.expiresAt = time.Now().Add(-time.Second)
	}
	webOtpStore.mu.Unlock()
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+expiredOriginCode+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("consume with expired origin session: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"token"`) {
		t.Errorf("no token may be issued with an expired origin session: %s", rec.Body.String())
	}
}

// While the originating session stays alive, consume succeeds, the
// origin session is NOT revoked (it is the marketing-host session;
// revoking it on consume would sign the user out there), and sibling
// codes from the same origin stay consumable.
func TestExchangeConsume_OriginAliveSucceedsAndOriginSurvives(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-origin-alive@test.com")

	code := issueExchangeCode(t, mux, token)
	sibling := issueExchangeCode(t, mux, token)

	// Pin the origin expiry: the liveness check must not extend it.
	webOtpStore.mu.Lock()
	sess, ok := webOtpStore.sessions[hashWebToken(token)]
	if !ok {
		webOtpStore.mu.Unlock()
		t.Fatal("origin session missing")
	}
	pinnedExpiry := time.Now().Add(2 * time.Minute)
	sess.expiresAt = pinnedExpiry
	webOtpStore.mu.Unlock()

	for _, c := range []string{code, sibling} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+c+`"}`)
		if rec.Code != http.StatusOK {
			t.Fatalf("consume with live origin: expected 200, got %d: %s", rec.Code, rec.Body.String())
		}
	}

	if got := webOtpStore.getSession(hashWebToken(token)); got != tenantID {
		t.Errorf("origin session must survive consume, resolves to %q want %q", got, tenantID)
	}
	webOtpStore.mu.Lock()
	sess, ok = webOtpStore.sessions[hashWebToken(token)]
	var expiryAfter time.Time
	if ok {
		expiryAfter = sess.expiresAt
	}
	webOtpStore.mu.Unlock()
	if !ok || !expiryAfter.Equal(pinnedExpiry) {
		t.Errorf("liveness check must not extend origin expiry: pinned %v, after %v (present %v)", pinnedExpiry, expiryAfter, ok)
	}
}

// Codes minted with no originating session (Google OAuth callback:
// the identity proof is the provider round-trip, there is no prior
// web session) still consume into a session for the bound tenant.
func TestExchangeConsume_EmptyOriginCodeStillConsumes(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "exchange-empty-origin@test.com")

	now := time.Now()
	code, err := webExchangeStore.mint(tenantID, "", now, now.Add(webSessionAbsoluteLifetime))
	if err != nil {
		t.Fatalf("mint: %v", err)
	}
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("empty-origin consume: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var body struct {
		Token string `json:"token"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil || body.Token == "" {
		t.Fatalf("expected a session token, got %s err %v", rec.Body.String(), err)
	}
	if got := webOtpStore.getSession(hashWebToken(body.Token)); got != tenantID {
		t.Errorf("empty-origin session resolves to %q, want %q", got, tenantID)
	}
}

// The origin binding is tenant-scoped: a code whose originating
// session resolves to a DIFFERENT tenant than the code's bound
// tenant is refused with the uniform 401, even while that session
// is alive — the binding can never launder one tenant's session
// into another tenant's successor.
func TestExchangeConsume_RefusesOriginSessionOfOtherTenant(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantA, _ := seedDashboardTenant(t, app, "exchange-origin-tenant-a@test.com")
	tenantB, _ := seedDashboardTenant(t, app, "exchange-origin-tenant-b@test.com")
	tokenB := "exchange-origin-tenant-b-session-token"
	webOtpStore.createSession(hashWebToken(tokenB), tenantB)

	now := time.Now()
	code, err := webExchangeStore.mint(tenantA, hashWebToken(tokenB), now, now.Add(time.Hour))
	if err != nil {
		t.Fatalf("mint: %v", err)
	}
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("consume with other tenant's origin session: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid or expired code") {
		t.Errorf("expected uniform invalid-or-expired error, got %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"token"`) {
		t.Errorf("no token may be issued across tenants: %s", rec.Body.String())
	}
	// Tenant B's own session is untouched by the refusal.
	if got := webOtpStore.getSession(hashWebToken(tokenB)); got != tenantB {
		t.Errorf("other tenant's origin session must survive, resolves to %q want %q", got, tenantB)
	}
}
