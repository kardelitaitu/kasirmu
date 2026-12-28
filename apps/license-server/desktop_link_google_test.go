package main

// Tests for the desktop device link (ADR #54 §2.5).
//
// The properties under test are the ones that make the flow safe: only a loopback
// redirect is accepted, only the device that started the link can consume its code, and
// the identity must be the claimed tenant's own account.

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync"
	"testing"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

const testVerifier = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG"

func TestLoopbackRedirectOnlyAcceptsLoopbackHTTPWithPort(t *testing.T) {
	for _, tc := range []struct {
		uri string
		ok  bool
	}{
		{"http://127.0.0.1:49152", true},
		{"http://127.0.0.1:49152/callback", true},
		{"http://[::1]:8080", true},
		{"http://127.0.0.1", false},
		{"https://127.0.0.1:49152", false},
		{"http://localhost:49152", false},
		{"http://evil.example.com:49152", false},
		{"https://kasir.mu/callback", false},
		{"", false},
		{"http://", false},
	} {
		if got := loopbackRedirect(tc.uri); got != tc.ok {
			t.Errorf("loopbackRedirect(%q) = %v, want %v", tc.uri, got, tc.ok)
		}
	}
}

// seedLinkDevice prepares a tenant whose account email matches the fake Google claims.
func seedLinkDevice(t *testing.T, app *tests.TestApp) (tenantID, apiKey string) {
	t.Helper()
	tenantID, _ = seedDashboardTenant(t, app, "owner@example.com")
	return tenantID, "key-owner@example.com"
}

// startBody builds the /start payload; state is the caller-chosen flow id.
func startBody(state string) string {
	return `{"machine_id":"mach-1","state":"` + state + `","code_verifier":"` + testVerifier +
		`","redirect_uri":"http://127.0.0.1:49152"}`
}

// linkFlow runs /start then /callback and returns the loopback link code.
func linkFlow(t *testing.T, mux http.Handler, apiKey, state string) string {
	t.Helper()
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer "+apiKey, startBody(state)); rec.Code != http.StatusOK {
		t.Fatalf("start(%s): %d %s", state, rec.Code, rec.Body.String())
	}
	rec := doJSON(mux, http.MethodGet, "/api/v1/desktop/link/google/callback?state="+state+"&code=auth-code", "", "")
	if rec.Code != http.StatusFound {
		t.Fatalf("callback(%s): %d %s", state, rec.Code, rec.Body.String())
	}
	location := rec.Header().Get("Location")
	// The loopback listener only accepts a callback carrying this flow's
	// state: without the echo, any local process that finds the ephemeral
	// port could inject a foreign code or error and kill the flow.
	parsed, err := url.Parse(location)
	if err != nil || parsed.Scheme+"://"+parsed.Host != "http://127.0.0.1:49152" ||
		parsed.Query().Get("link_code") == "" || parsed.Query().Get("state") != state {
		t.Fatalf("Location = %q, want the loopback listener carrying a code and the flow state %q", location, state)
	}
	return parsed.Query().Get("link_code")
}

// The wizard shows this reason, so the branch that produces it must be exercised: a refusal
// resolved correctly is still useless if the callback answers with a code or a blank page.
func TestDesktopLinkCallbackHandsTheReasonBackForARefusedIdentity(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	claims := validClaims("client-abc")
	claims["email_verified"] = false
	restore := fakeGoogleToken(t, claims)
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer "+apiKey,
		startBody("0123456789abcdef")); rec.Code != http.StatusOK {
		t.Fatalf("start: %d %s", rec.Code, rec.Body.String())
	}
	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=0123456789abcdef&code=auth-code", "", "")
	if rec.Code != http.StatusFound {
		t.Fatalf("callback: %d %s", rec.Code, rec.Body.String())
	}
	location := rec.Header().Get("Location")
	if location != "http://127.0.0.1:49152?link_error=refused_unverified&state=0123456789abcdef" {
		t.Fatalf("Location = %q, want the loopback listener carrying the refusal", location)
	}
	// And a refusal must not leave an identity behind.
	if rows := identityRows(t, app, providerGoogle, "1234567890"); len(rows) != 0 {
		t.Errorf("a refused identity must not be stored, got %d row(s)", len(rows))
	}
}

// A token minted for a DIFFERENT client is the failure a wrong OZ_GOOGLE_CLIENT_ID produces, and
// it must surface as a reason rather than as a link or a crash.
func TestDesktopLinkCallbackRefusesATokenForAnotherClient(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("some-other-client"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer "+apiKey,
		startBody("0123456789abcdef")); rec.Code != http.StatusOK {
		t.Fatalf("start: %d %s", rec.Code, rec.Body.String())
	}
	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=0123456789abcdef&code=auth-code", "", "")
	if rec.Code != http.StatusFound {
		t.Fatalf("callback: %d %s", rec.Code, rec.Body.String())
	}
	if location := rec.Header().Get("Location"); location != "http://127.0.0.1:49152?link_error=invalid_token&state=0123456789abcdef" {
		t.Fatalf("Location = %q, want the loopback listener carrying invalid_token", location)
	}
	if rows := identityRows(t, app, providerGoogle, "1234567890"); len(rows) != 0 {
		t.Errorf("a token for another client must link nothing, got %d row(s)", len(rows))
	}
}

func TestDesktopLinkStartRequiresARegisteredDevice(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedLinkDevice(t, app)
	body := startBody("0123456789abcdef")

	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "", body); rec.Code != http.StatusUnauthorized {
		t.Fatalf("no credentials must be 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer wrong-key", body); rec.Code != http.StatusUnauthorized {
		t.Fatalf("an unknown key must be 401, got %d: %s", rec.Code, rec.Body.String())
	}
	unregistered := strings.Replace(body, "mach-1", "mach-unregistered", 1)
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer key-owner@example.com", unregistered); rec.Code != http.StatusForbidden {
		t.Fatalf("an unregistered machine must be 403, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestDesktopLinkStartRefusesANonLoopbackRedirect(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)
	// Without this check the callback would redirect a one-time code to any host.
	body := `{"machine_id":"mach-1","state":"0123456789abcdef","code_verifier":"` + testVerifier + `","redirect_uri":"https://evil.example.com/steal"}`
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer "+apiKey, body)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for a foreign redirect, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestDesktopLinkStartReturnsAConsentURLWithTheDerivedChallenge(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer "+apiKey, startBody("0123456789abcdef"))
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var parsed struct {
		AuthorizeURL string `json:"authorizeUrl"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &parsed); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	u, err := url.Parse(parsed.AuthorizeURL)
	if err != nil {
		t.Fatalf("authorizeUrl does not parse: %v", err)
	}
	q := u.Query()
	if got := q.Get("code_challenge"); got != pkceChallenge(testVerifier) {
		t.Errorf("code_challenge = %q, want S256 of the verifier", got)
	}
	if got := q.Get("code_challenge_method"); got != "S256" {
		t.Errorf("code_challenge_method = %q", got)
	}
	if got := q.Get("state"); got != "0123456789abcdef" {
		t.Errorf("state = %q, want the caller's own value", got)
	}
	if got := q.Get("redirect_uri"); !strings.HasSuffix(got, linkPath) {
		t.Errorf("redirect_uri = %q, want this flow's callback path", got)
	}
	if n := desktopLinkState.len(); n != 1 {
		t.Errorf("the start must leave exactly one pending link, got %d", n)
	}
}

func TestDesktopLinkCallbackBindsTheIdentityAndHandsOffToLoopback(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, apiKey := seedLinkDevice(t, app)

	code := linkFlow(t, mux, apiKey, "0123456789abcdef")

	// 1. The device that started the link consumes it and learns the account.
	consumed := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "Bearer "+apiKey,
		`{"link_code":"`+code+`","machine_id":"mach-1"}`)
	if consumed.Code != http.StatusOK {
		t.Fatalf("consume: %d %s", consumed.Code, consumed.Body.String())
	}
	var body map[string]any
	if err := json.Unmarshal(consumed.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if body["tenantId"] != tenantID {
		t.Errorf("tenantId = %v, want %v", body["tenantId"], tenantID)
	}
	if body["email"] != "owner@example.com" {
		t.Errorf("email = %v", body["email"])
	}
	if rows := identityRows(t, app, providerGoogle, "1234567890"); len(rows) != 1 || rows[0].GetString("tenant") != tenantID {
		t.Errorf("the identity must be linked to the claimed tenant, got %d row(s)", len(rows))
	}

	// 2. Single-use: the same code again is refused.
	if again := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "Bearer "+apiKey, `{"link_code":"`+code+`","machine_id":"mach-1"}`); again.Code != http.StatusBadRequest {
		t.Errorf("a replayed code must be refused, got %d", again.Code)
	}

	// 3. Device binding: a FRESH code cannot be spent by another machine, even one
	// registered to the same tenant with valid credentials of its own.
	machines, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		t.Fatalf("tenant_machines: %v", err)
	}
	second := core.NewRecord(machines)
	second.Set("tenant_id", tenantID)
	second.Set("machine_id", "mach-2")
	if err := app.Save(second); err != nil {
		t.Fatalf("save second machine: %v", err)
	}
	freshCode := linkFlow(t, mux, apiKey, "fedcba9876543210")
	foreign := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "Bearer "+apiKey,
		`{"link_code":"`+freshCode+`","machine_id":"mach-2"}`)
	if foreign.Code != http.StatusBadRequest {
		t.Errorf("another machine must not consume the code, got %d: %s", foreign.Code, foreign.Body.String())
	}
}

func TestDesktopLinkPreActivationAllowsUnactivatedDevice(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// An unactivated device has no tenant yet and sends pre_activation: true with no Bearer token.
	startPayload := `{"machine_id":"mach-new","state":"0123456789abcdef","code_verifier":"` + testVerifier +
		`","redirect_uri":"http://127.0.0.1:49152","pre_activation":true}`
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "", startPayload)
	if rec.Code != http.StatusOK {
		t.Fatalf("pre-activation start failed: %d %s", rec.Code, rec.Body.String())
	}

	// Google callback runs and resolves identity (creates or links tenant for owner@example.com).
	cb := doJSON(mux, http.MethodGet, "/api/v1/desktop/link/google/callback?state=0123456789abcdef&code=auth-code", "", "")
	if cb.Code != http.StatusFound {
		t.Fatalf("pre-activation callback failed: %d %s", cb.Code, cb.Body.String())
	}
	location := cb.Header().Get("Location")
	parsed, err := url.Parse(location)
	if err != nil || parsed.Query().Get("link_code") == "" ||
		parsed.Query().Get("state") != "0123456789abcdef" {
		t.Fatalf("Location = %q, want loopback code carrying the flow state", location)
	}
	code := parsed.Query().Get("link_code")

	// Consume code with pre_activation: true and machine_id
	consumed := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "",
		`{"link_code":"`+code+`","machine_id":"mach-new","pre_activation":true}`)
	if consumed.Code != http.StatusOK {
		t.Fatalf("pre-activation consume failed: %d %s", consumed.Code, consumed.Body.String())
	}
	var body map[string]any
	if err := json.Unmarshal(consumed.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if body["email"] != "owner@example.com" {
		t.Errorf("email = %v, want owner@example.com", body["email"])
	}
	if body["tenantId"] == "" || body["tenantId"] == nil {
		t.Errorf("expected tenantId to be non-empty")
	}
}

// TestLoopbackRedirectRefusesQueryFragmentUserinfoAndBadPort: the
// callback builds the handoff by string concatenation
// (redirectURI + "?link_code=...&state=..."), so a redirect_uri already
// carrying a query or fragment swallows the code into a place the
// loopback listener never parses (fragment) or misparses (second "?"),
// and userinfo/port shapes a browser refuses or reinterprets must not
// be minted into a pending flow.
func TestLoopbackRedirectRefusesQueryFragmentUserinfoAndBadPort(t *testing.T) {
	for _, uri := range []string{
		"http://127.0.0.1:49152/callback?next=/x",
		"http://127.0.0.1:49152/callback#frag",
		"http://user:pass@127.0.0.1:49152/callback",
		"http://127.0.0.1:0/callback",
		"http://127.0.0.1:99999/callback",
	} {
		if loopbackRedirect(uri) {
			t.Errorf("loopbackRedirect(%q) = true, want false", uri)
		}
	}
}

// setLinkTenantStatus flips a seeded tenant's account status in place.
func setLinkTenantStatus(t *testing.T, app *tests.TestApp, tenantID, status string) {
	t.Helper()
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("load tenant: %v", err)
	}
	tenant.Set("status", status)
	if err := app.Save(tenant); err != nil {
		t.Fatalf("set tenant status %q: %v", status, err)
	}
}

// The Google link doors issue the same sync-terminal credential as the
// emailed-code link and pairing claim, both of which refuse a non-active
// account with 403 "this account is not active". The start door must
// refuse too, on both the device-authenticated and the pre-activation
// branch that names a tenant by its api_key, leaving no pending flow.
func TestDesktopLinkGoogleStartRefusesNonActiveTenant(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, apiKey := seedLinkDevice(t, app)
	setLinkTenantStatus(t, app, tenantID, "suspended")

	pendingBefore := desktopLinkState.len()
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("0123456789abcdef"))
	if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "this account is not active") {
		t.Fatalf("suspended start: got %d %s, want 403 this account is not active", rec.Code, rec.Body.String())
	}
	preActivation := `{"machine_id":"mach-1","state":"fedcba9876543210","code_verifier":"` + testVerifier +
		`","redirect_uri":"http://127.0.0.1:49152","pre_activation":true}`
	rec = doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer "+apiKey, preActivation)
	if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "this account is not active") {
		t.Fatalf("suspended pre-activation start: got %d %s, want 403 this account is not active", rec.Code, rec.Body.String())
	}
	if n := desktopLinkState.len(); n != pendingBefore {
		t.Errorf("refused starts changed pending links %d -> %d, want unchanged", pendingBefore, n)
	}
}

// An account suspended inside the state TTL must not complete the link:
// no identity row, no machine registration, no loopback code — the
// callback hands the wizard a refusal reason instead.
func TestDesktopLinkGoogleCallbackRefusesTenantSuspendedInsideTTL(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, apiKey := seedLinkDevice(t, app)

	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("0123456789abcdef")); rec.Code != http.StatusOK {
		t.Fatalf("start: %d %s", rec.Code, rec.Body.String())
	}
	setLinkTenantStatus(t, app, tenantID, "suspended")
	codesBefore := desktopLinkCodes.len()
	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=0123456789abcdef&code=auth-code", "", "")
	if rec.Code != http.StatusFound {
		t.Fatalf("callback: %d %s", rec.Code, rec.Body.String())
	}
	if location := rec.Header().Get("Location"); location !=
		"http://127.0.0.1:49152?link_error=account_not_active&state=0123456789abcdef" {
		t.Fatalf("Location = %q, want the loopback listener carrying account_not_active", location)
	}
	if rows := identityRows(t, app, providerGoogle, "1234567890"); len(rows) != 0 {
		t.Errorf("a suspended tenant must gain no identity link, got %d row(s)", len(rows))
	}
	if n := desktopLinkCodes.len(); n != codesBefore {
		t.Errorf("refused callback changed link codes %d -> %d, want unchanged", codesBefore, n)
	}
	machines, err := app.FindRecordsByFilter("tenant_machines",
		"tenant_id = {:tid}", "", 0, 0, map[string]any{"tid": tenantID})
	if err != nil {
		t.Fatalf("list machines: %v", err)
	}
	if len(machines) != 1 {
		t.Errorf("refused callback registered machines: got %d rows, want the seeded 1", len(machines))
	}
}

// Consume is the credential-issuing door: an account suspended inside
// the code TTL earns no sync terminal, on either the device-authenticated
// or the pre-activation branch, and the refusal must not burn the code —
// a reactivated account still spends the same code inside its TTL,
// exactly as the emailed-code consume and pairing claim preserve theirs.
func TestDesktopLinkConsumeRefusesNonActiveTenantAndPreservesCode(t *testing.T) {
	var mu sync.Mutex
	registrations := 0
	stub := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		registrations++
		mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"terminal_id":"mach-1","device_secret":"ds-link"}`))
	}))
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	// After dashboardMux: setupDirectApp installs its own admin key env.
	t.Setenv("OZ_ADMIN_KEY", "test-admin-key")
	tenantID, apiKey := seedLinkDevice(t, app)

	code := linkFlow(t, mux, apiKey, "0123456789abcdef")
	setLinkTenantStatus(t, app, tenantID, "suspended")
	consumeBody := `{"link_code":"` + code + `","machine_id":"mach-1"}`
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "Bearer "+apiKey, consumeBody)
	if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "this account is not active") {
		t.Fatalf("suspended consume: got %d %s, want 403 this account is not active", rec.Code, rec.Body.String())
	}
	preActivationBody := `{"link_code":"` + code + `","machine_id":"mach-1","pre_activation":true}`
	rec = doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "", preActivationBody)
	if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "this account is not active") {
		t.Fatalf("suspended pre-activation consume: got %d %s, want 403 this account is not active", rec.Code, rec.Body.String())
	}
	mu.Lock()
	gotRegistrations := registrations
	mu.Unlock()
	if gotRegistrations != 0 {
		t.Fatalf("sync terminal registered %d times for a suspended tenant, want 0", gotRegistrations)
	}

	setLinkTenantStatus(t, app, tenantID, "active")
	rec = doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "Bearer "+apiKey, consumeBody)
	if rec.Code != http.StatusOK {
		t.Fatalf("consume after reactivation: got %d %s, want the preserved code to spend", rec.Code, rec.Body.String())
	}
	mu.Lock()
	gotRegistrations = registrations
	mu.Unlock()
	if gotRegistrations != 1 {
		t.Errorf("sync terminal registered %d times after reactivation, want 1", gotRegistrations)
	}
}
