package main

// Coverage slice K (desktop_link_google.go): start/callback/consume
// refusal branches and the pinned-callback derivation.

import (
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

func TestLoopbackRedirect_UnparseableURL(t *testing.T) {
	for _, uri := range []string{
		"http://127.0.0.1:49152/%zz",  // invalid percent-escape: url.Parse fails
		"http://127.0.0.1:49152/\x7f", // control character
		"://127.0.0.1:49152",          // no scheme
	} {
		if loopbackRedirect(uri) {
			t.Errorf("loopbackRedirect(%q) = true, want false", uri)
		}
	}
}

func TestDesktopLinkCallbackURI_PinnedOverrideSharesOrigin(t *testing.T) {
	t.Setenv("OZ_GOOGLE_REDIRECT_URI", "https://license.kasir.mu"+googleWebCallbackPath)
	e := &core.RequestEvent{}
	e.Request = httptest.NewRequest(http.MethodGet, "https://attacker.example.com/", nil)
	if got, want := desktopLinkCallbackURI(e), "https://license.kasir.mu"+linkPath; got != want {
		t.Errorf("desktopLinkCallbackURI = %q, want %q (pinned origin, link path)", got, want)
	}
	t.Setenv("OZ_GOOGLE_REDIRECT_URI", "https://evil.example.com"+googleWebCallbackPath)
	if got, want := desktopLinkCallbackURI(e), "https://attacker.example.com"+linkPath; got != want {
		t.Errorf("unvalidated override must fall back to the request host: got %q want %q", got, want)
	}
}

func TestGenerateLinkCode_RandFailure(t *testing.T) {
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })
	code, err := generateLinkCode()
	if !errors.Is(err, errRandDown) || code != "" {
		t.Errorf("generateLinkCode with a dead CSPRNG = %q, %v; want no code and the failure", code, err)
	}
}

func TestDesktopLinkStart_RefusalShapes(t *testing.T) {
	// Unconfigured: 503 before the body is even read.
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("0123456789abcdef"))
	if rec.Code != http.StatusServiceUnavailable {
		t.Errorf("unconfigured start: got %d, want 503", rec.Code)
	}

	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	pendingBefore := desktopLinkState.len()
	// Malformed JSON.
	rec = doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, `{not json`)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("malformed JSON: got %d, want 400", rec.Code)
	}
	// Verifier outside the PKCE 43-128 window, both sides.
	for _, verifier := range []string{strings.Repeat("a", 42), strings.Repeat("a", 129)} {
		body := `{"machine_id":"mach-1","state":"0123456789abcdef","code_verifier":"` +
			verifier + `","redirect_uri":"http://127.0.0.1:49152"}`
		rec = doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start", "Bearer "+apiKey, body)
		if rec.Code != http.StatusBadRequest ||
			!strings.Contains(rec.Body.String(), "code_verifier") {
			t.Errorf("verifier len %d: got %d %s, want a code_verifier 400",
				len(verifier), rec.Code, rec.Body.String())
		}
	}
	// A refused start must leave no pending flow behind.
	if n := desktopLinkState.len(); n != pendingBefore {
		t.Errorf("refused starts changed pending links %d -> %d, want unchanged", pendingBefore, n)
	}
}

func TestDesktopLinkStart_StoreFullIs503(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	orig := desktopLinkState
	full := newPendingStore[*desktopLinkPending](1)
	full.put("already-pending", &desktopLinkPending{expiresAt: time.Now().Add(time.Minute)})
	desktopLinkState = full
	defer func() { desktopLinkState = orig }()

	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("0123456789abcdef"))
	if rec.Code != http.StatusServiceUnavailable {
		t.Errorf("full link store: got %d, want 503: %s", rec.Code, rec.Body.String())
	}
}

func TestDesktopLinkCallback_UnconfiguredAndMissingParams(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=x&code=y", "", "")
	if rec.Code != http.StatusServiceUnavailable {
		t.Errorf("unconfigured callback: got %d, want 503", rec.Code)
	}

	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	for _, path := range []string{
		"/api/v1/desktop/link/google/callback",
		"/api/v1/desktop/link/google/callback?state=only-state",
		"/api/v1/desktop/link/google/callback?code=only-code",
	} {
		rec = doJSON(mux, http.MethodGet, path, "", "")
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s: got %d, want 400", path, rec.Code)
		}
	}
}

func TestDesktopLinkCallback_ExchangeFailureRedirectsWithReason(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	previous := googleTokenEndpoint
	googleTokenEndpoint = "http://127.0.0.1:1/token"
	defer func() { googleTokenEndpoint = previous }()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("0123456789abcdef")); rec.Code != http.StatusOK {
		t.Fatalf("start: %d %s", rec.Code, rec.Body.String())
	}
	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=0123456789abcdef&code=auth-code", "", "")
	want := "http://127.0.0.1:49152?link_error=exchange_failed&state=0123456789abcdef"
	if rec.Code != http.StatusFound || rec.Header().Get("Location") != want {
		t.Errorf("exchange failure: got %d Location %q, want %q",
			rec.Code, rec.Header().Get("Location"), want)
	}
}

func TestDesktopLinkCallback_ResolveFailureAndCodeMintFailure(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	// A pending link whose claimed tenant has since been deleted:
	// resolution errors and the loopback listener gets the generic
	// server_error, never the diagnosis.
	if !desktopLinkState.put("0123456789abcdef", &desktopLinkPending{
		tenantID: "tenant-that-is-gone", machineID: "mach-1",
		verifier: testVerifier, redirectURI: "http://127.0.0.1:49152",
		expiresAt: time.Now().Add(time.Minute),
	}) {
		t.Fatal("could not seed the pending link")
	}
	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=0123456789abcdef&code=auth-code", "", "")
	want := "http://127.0.0.1:49152?link_error=server_error&state=0123456789abcdef"
	if rec.Code != http.StatusFound || rec.Header().Get("Location") != want {
		t.Errorf("resolve failure: got %d Location %q, want %q",
			rec.Code, rec.Header().Get("Location"), want)
	}

	// Kill the CSPRNG at link-code mint: the identity resolves but no
	// code may be handed out.
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("fedcba9876543210")); rec.Code != http.StatusOK {
		t.Fatalf("start: %d %s", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=fedcba9876543210&code=auth-code", "", "")
	want = "http://127.0.0.1:49152?link_error=server_error&state=fedcba9876543210"
	if rec.Code != http.StatusFound || rec.Header().Get("Location") != want {
		t.Errorf("code mint failure: got %d Location %q, want %q",
			rec.Code, rec.Header().Get("Location"), want)
	}
	if strings.Contains(rec.Header().Get("Location"), "link_code=") {
		t.Error("a failed mint must not hand out a link code")
	}
}

func TestDesktopLinkCallback_CodeStoreFullIsBusy(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	orig := desktopLinkCodes
	full := newPendingStore[*desktopLinkCode](1)
	full.put("already-pending", &desktopLinkCode{expiresAt: time.Now().Add(time.Minute)})
	desktopLinkCodes = full
	defer func() { desktopLinkCodes = orig }()

	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("0123456789abcdef")); rec.Code != http.StatusOK {
		t.Fatalf("start: %d %s", rec.Code, rec.Body.String())
	}
	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=0123456789abcdef&code=auth-code", "", "")
	want := "http://127.0.0.1:49152?link_error=busy&state=0123456789abcdef"
	if rec.Code != http.StatusFound || rec.Header().Get("Location") != want {
		t.Errorf("full code store: got %d Location %q, want %q",
			rec.Code, rec.Header().Get("Location"), want)
	}
}

func TestDesktopLinkConsume_MalformedJSON(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "", `{not json`)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("malformed consume body: got %d, want 400", rec.Code)
	}
}

func TestDesktopLinkStart_MoreRefusalShapes(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	// Blank machine_id on the authenticated door.
	body := `{"machine_id":"","state":"0123456789abcdef","code_verifier":"` + testVerifier +
		`","redirect_uri":"http://127.0.0.1:49152"}`
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, body); rec.Code != http.StatusBadRequest {
		t.Errorf("blank machine_id: got %d, want 400", rec.Code)
	}
	// Blank machine_id on the pre-activation door.
	body = `{"machine_id":" ","state":"0123456789abcdef","code_verifier":"` + testVerifier +
		`","redirect_uri":"http://127.0.0.1:49152","pre_activation":true}`
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"", body); rec.Code != http.StatusBadRequest {
		t.Errorf("pre-activation blank machine_id: got %d, want 400", rec.Code)
	}
	// Invalid state shape.
	body = `{"machine_id":"mach-1","state":"short","code_verifier":"` + testVerifier +
		`","redirect_uri":"http://127.0.0.1:49152"}`
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, body); rec.Code != http.StatusBadRequest ||
		!strings.Contains(rec.Body.String(), "state") {
		t.Errorf("invalid state: got %d %s, want a state 400", rec.Code, rec.Body.String())
	}
	// Pre-activation WITH a device credential: the tenant is resolved
	// from the credential and bound into the pending link.
	body = `{"machine_id":"mach-1","state":"0123456789abcdef","code_verifier":"` + testVerifier +
		`","redirect_uri":"http://127.0.0.1:49152","pre_activation":true}`
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, body); rec.Code != http.StatusOK {
		t.Errorf("pre-activation with credential: got %d, want 200: %s",
			rec.Code, rec.Body.String())
	}
	pending, ok := desktopLinkState.take("0123456789abcdef")
	if !ok || pending.tenantID == "" {
		t.Error("the pending link must carry the credential's tenant")
	}
}

func TestDesktopLinkCallback_UnknownStateAndConsumeRefusals(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedLinkDevice(t, app)

	rec := doJSON(mux, http.MethodGet,
		"/api/v1/desktop/link/google/callback?state=never-issued&code=auth-code", "", "")
	if rec.Code != http.StatusBadRequest {
		t.Errorf("unknown state: got %d, want 400", rec.Code)
	}
	// Consume without device credentials: authenticateDevice refuses
	// before the code store is touched.
	rec = doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "",
		`{"link_code":"whatever","machine_id":"mach-1"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("unauthenticated consume: got %d, want 401", rec.Code)
	}
	// Pre-activation consume still requires a machine_id (the binding).
	rec = doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "",
		`{"link_code":"whatever","machine_id":"","pre_activation":true}`)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("pre-activation consume without machine: got %d, want 400", rec.Code)
	}
}

func TestDesktopLinkStart_MachineLookupFailureIs500(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)
	// The machine registry being unavailable is a server error, not a
	// 403: the device may well be registered, we just cannot tell.
	if _, err := app.DB().NewQuery("DROP TABLE tenant_machines").Execute(); err != nil {
		t.Fatalf("drop tenant_machines: %v", err)
	}
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/google/start",
		"Bearer "+apiKey, startBody("0123456789abcdef"))
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("machine lookup failure: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
}
