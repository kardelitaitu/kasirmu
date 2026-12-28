package main

// Coverage slice K (web_oauth_google.go): claim-shape edges and the
// callback/start refusal branches.

import (
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

func TestAudienceMatches_Shapes(t *testing.T) {
	for _, tc := range []struct {
		raw      string
		clientID string
		want     bool
	}{
		{`"client-abc"`, "client-abc", true},
		{`"other"`, "client-abc", false},
		{`["other","client-abc"]`, "client-abc", true},
		{`["other","third"]`, "client-abc", false},
		{`[]`, "client-abc", false},
		{`12345`, "client-abc", false}, // neither string nor array
		{`{"aud":"client-abc"}`, "client-abc", false},
		{``, "client-abc", false},   // aud absent
		{`"client-abc"`, "", false}, // no configured client
	} {
		if got := audienceMatches(json.RawMessage(tc.raw), tc.clientID); got != tc.want {
			t.Errorf("audienceMatches(%s, %q) = %v, want %v", tc.raw, tc.clientID, got, tc.want)
		}
	}
}

func TestDecodeIDTokenClaims_PaddedAndNonJSONPayloads(t *testing.T) {
	claims := validClaims("client-abc")
	raw, err := json.Marshal(claims)
	if err != nil {
		t.Fatal(err)
	}
	// Padded base64url: RawURLEncoding refuses the '=' padding, so this
	// only passes through the padded retry.
	padded := "header." + base64.URLEncoding.EncodeToString(raw) + ".signature"
	if !strings.Contains(padded, "=") {
		t.Fatalf("fixture must actually carry padding: %q", padded)
	}
	decoded, err := decodeIDTokenClaims(padded)
	if err != nil {
		t.Fatalf("padded payload must decode: %v", err)
	}
	if decoded.Sub != "1234567890" {
		t.Errorf("sub = %q, want 1234567890", decoded.Sub)
	}
	// Valid base64url wrapping non-JSON must be refused as not-JSON, not
	// silently zero-valued into a claims struct.
	notJSON := "header." + base64.RawURLEncoding.EncodeToString([]byte("not json at all")) + ".signature"
	if _, err := decodeIDTokenClaims(notJSON); err == nil ||
		!strings.Contains(err.Error(), "not JSON") {
		t.Errorf("non-JSON payload: err = %v, want the not-JSON refusal", err)
	}
}

func TestExchangeOAuthCode_UnreadableBody(t *testing.T) {
	// A token endpoint that promises more bytes than it sends: the read
	// fails mid-body and must surface as an exchange error, never a
	// half-parsed token.
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hj, ok := w.(http.Hijacker)
		if !ok {
			t.Error("test server cannot hijack")
			return
		}
		conn, buf, err := hj.Hijack()
		if err != nil {
			t.Error(err)
			return
		}
		defer conn.Close()
		fmt.Fprintf(buf, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 4096\r\n\r\n{\"id_token\":\"trunc")
		buf.Flush()
	}))
	defer server.Close()
	_, err := exchangeOAuthCode(server.URL, "client-abc", "secret",
		"https://license.kasir.mu"+googleWebCallbackPath, "code", "verifier")
	if err == nil || !strings.Contains(err.Error(), "could not be read") {
		t.Errorf("truncated token response: err = %v, want the read failure", err)
	}
}

func TestNewOAuthState_RandFailures(t *testing.T) {
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })
	if _, _, _, err := newOAuthState(); !errors.Is(err, errRandDown) ||
		!strings.Contains(err.Error(), "state") {
		t.Errorf("state draw failure: err = %v", err)
	}
	// State draw succeeds, verifier draw fails: no half-minted pair may
	// escape (a state without its verifier could never complete PKCE).
	calls := 0
	stubRandRead(t, func(b []byte) (int, error) {
		calls++
		if calls == 1 {
			return len(b), nil
		}
		return 0, errRandDown
	})
	state, verifier, challenge, err := newOAuthState()
	if !errors.Is(err, errRandDown) || !strings.Contains(err.Error(), "verifier") {
		t.Errorf("verifier draw failure: err = %v", err)
	}
	if state != "" || verifier != "" || challenge != "" {
		t.Error("a failed mint must return no partial state/verifier/challenge")
	}
}

func TestOAuthRedirectURI_PinnedOverrideWins(t *testing.T) {
	t.Setenv("OZ_GOOGLE_REDIRECT_URI", "https://license.kasir.mu"+googleWebCallbackPath)
	e := &core.RequestEvent{}
	e.Request = httptest.NewRequest(http.MethodGet, "https://attacker.example.com/", nil)
	if got := oauthRedirectURI(e); got != "https://license.kasir.mu"+googleWebCallbackPath {
		t.Errorf("pinned redirect URI = %q, want the validated override, not the request host", got)
	}
	// An unvalidated override is ignored and the request host is used.
	t.Setenv("OZ_GOOGLE_REDIRECT_URI", "https://evil.example.com"+googleWebCallbackPath)
	if got := oauthRedirectURI(e); got != "https://attacker.example.com"+googleWebCallbackPath {
		t.Errorf("unvalidated override must fall back to the request host, got %q", got)
	}
}

// oauthCallbackRequest drives the callback through the real router with
// a seeded pending flow and matching state cookie.
func oauthCallbackRequest(t *testing.T, mux http.Handler, state, verifier, next string) *httptest.ResponseRecorder {
	t.Helper()
	if !googleOAuthState.put(state, &oauthPending{
		next: next, verifier: verifier, expiresAt: time.Now().Add(time.Minute),
	}) {
		t.Fatal("could not seed the pending flow")
	}
	req := httptest.NewRequest(http.MethodGet,
		"/api/v1/web/oauth/google/callback?state="+state+"&code=auth-code", nil)
	req.AddCookie(&http.Cookie{Name: oauthStateCookie, Value: state})
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	return rec
}

func TestOAuthCallback_UnconfiguredAndMissingParams(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	rec := doJSON(mux, http.MethodGet, "/api/v1/web/oauth/google/callback?state=x&code=y", "", "")
	if rec.Code != http.StatusServiceUnavailable {
		t.Errorf("unconfigured callback: got %d, want 503", rec.Code)
	}

	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	for _, path := range []string{
		"/api/v1/web/oauth/google/callback",
		"/api/v1/web/oauth/google/callback?state=only-state",
		"/api/v1/web/oauth/google/callback?code=only-code",
	} {
		rec = doJSON(mux, http.MethodGet, path, "", "")
		if rec.Code != http.StatusFound ||
			!strings.Contains(rec.Header().Get("Location"), "/en/login?oauth=state") {
			t.Errorf("%s: got %d Location %q, want the state-failure navigation",
				path, rec.Code, rec.Header().Get("Location"))
		}
	}
}

func TestOAuthCallback_InvalidIDTokenAndReservedIdentity(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// Token minted for another client: exchange succeeds, claims refuse.
	restore := fakeGoogleToken(t, validClaims("some-other-client"))
	state, verifier, _, err := newOAuthState()
	if err != nil {
		t.Fatal(err)
	}
	rec := oauthCallbackRequest(t, mux, state, verifier, "/en/account")
	restore()
	if rec.Code != http.StatusFound ||
		!strings.Contains(rec.Header().Get("Location"), "oauth=failed") {
		t.Errorf("foreign-audience token: got %d Location %q, want oauth=failed",
			rec.Code, rec.Header().Get("Location"))
	}

	// The reserved admin identity must never be linked/created through
	// the web door, even with a provider-verified address.
	claims := validClaims("client-abc")
	claims["email"] = defaultAdminEmail
	restore = fakeGoogleToken(t, claims)
	defer restore()
	state, verifier, _, err = newOAuthState()
	if err != nil {
		t.Fatal(err)
	}
	rec = oauthCallbackRequest(t, mux, state, verifier, "/en/account")
	if rec.Code != http.StatusFound ||
		!strings.Contains(rec.Header().Get("Location"), "oauth=reserved") {
		t.Errorf("reserved identity: got %d Location %q, want oauth=reserved",
			rec.Code, rec.Header().Get("Location"))
	}
	if rows := identityRows(t, app, providerGoogle, "1234567890"); len(rows) != 0 {
		t.Errorf("a reserved identity must not be stored, got %d row(s)", len(rows))
	}
}

func TestOAuthCallback_ResolveFailureIsGeneric(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// An identity bound to a tenant that no longer exists: resolution
	// errors, and the browser must get the generic failure navigation,
	// not the diagnosis.
	col, err := app.FindCollectionByNameOrId("tenant_identities")
	if err != nil {
		t.Fatal(err)
	}
	tenantID, _ := seedDashboardTenant(t, app, "bound@example.com")
	row := core.NewRecord(col)
	row.Set("provider", providerGoogle)
	row.Set("subject", "1234567890")
	row.Set("email_at_provider", "owner@example.com")
	row.Set("tenant", tenantID)
	if err := app.Save(row); err != nil {
		t.Fatalf("seed identity row: %v", err)
	}
	// Simulate the bound tenant having been deleted out from under the
	// identity (the relation field refuses a dangling id at save time).
	if _, err := app.DB().NewQuery(
		"UPDATE tenant_identities SET tenant = 'tenant-that-is-gone' WHERE id = {:id}",
	).Bind(map[string]any{"id": row.Id}).Execute(); err != nil {
		t.Fatalf("dangle identity row: %v", err)
	}
	state, verifier, _, err := newOAuthState()
	if err != nil {
		t.Fatal(err)
	}
	rec := oauthCallbackRequest(t, mux, state, verifier, "/en/account")
	if rec.Code != http.StatusFound ||
		!strings.Contains(rec.Header().Get("Location"), "oauth=failed") {
		t.Errorf("resolve failure: got %d Location %q, want oauth=failed",
			rec.Code, rec.Header().Get("Location"))
	}
	if strings.Contains(rec.Body.String(), "tenant-that-is-gone") {
		t.Error("the resolve diagnosis must stay in the log, not the response")
	}
}

func TestOAuthCallback_NextWithQueryKeepsCodeSeparate(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	t.Setenv("OZ_WEB_SITE_URL", "https://kasir.mu")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	state, verifier, _, err := newOAuthState()
	if err != nil {
		t.Fatal(err)
	}
	rec := oauthCallbackRequest(t, mux, state, verifier, "/en/account?plan=pro")
	location := rec.Header().Get("Location")
	if rec.Code != http.StatusFound ||
		!strings.HasPrefix(location, "https://kasir.mu/en/account?plan=pro&code=") {
		t.Errorf("Location = %q, want the handoff code appended with & after the existing query", location)
	}
}

func TestOAuthStart_StoreFullAndRandFailure(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// Pending-store ceiling: a full store answers 503 and sets no state
	// cookie (a cookie without a pending flow could never complete).
	orig := googleOAuthState
	full := newPendingStore[*oauthPending](1)
	full.put("already-pending", &oauthPending{expiresAt: time.Now().Add(time.Minute)})
	googleOAuthState = full
	defer func() { googleOAuthState = orig }()
	rec := doJSON(mux, http.MethodGet, "/api/v1/web/oauth/google/start", "", "")
	if rec.Code != http.StatusServiceUnavailable {
		t.Errorf("full pending store: got %d, want 503", rec.Code)
	}
	for _, c := range rec.Result().Cookies() {
		if c.Name == oauthStateCookie && c.Value != "" {
			t.Error("a refused start must not set a state cookie")
		}
	}
	googleOAuthState = orig

	// Dead CSPRNG: 500, and no pending flow is left behind.
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })
	before := googleOAuthState.len()
	rec = doJSON(mux, http.MethodGet, "/api/v1/web/oauth/google/start", "", "")
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("dead CSPRNG at start: got %d, want 500", rec.Code)
	}
	if googleOAuthState.len() != before {
		t.Error("a failed start must leave no pending flow")
	}
}
