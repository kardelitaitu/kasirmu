package main

// Tests for sync-terminal registration at link time (ADR #54 §2.5 steps 6-7).
//
// Two properties matter: the registration actually reaches the sync service with the admin
// key and the right body, and a sync service that is missing or failing does NOT fail the
// link — it reports `terminal.issued=false` so the caller can see the difference.

import (
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// syncStub stands in for the sync service and records what it was asked.
func syncStub(t *testing.T, status int, body string) (*httptest.Server, *recordedTerminal) {
	t.Helper()
	seen := &recordedTerminal{}
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen.method = r.Method
		seen.path = r.URL.Path
		seen.adminKey = r.Header.Get("x-admin-key")
		raw, _ := io.ReadAll(r.Body)
		_ = json.Unmarshal(raw, &seen.body)
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(status)
		_, _ = io.WriteString(w, body)
	}))
	return server, seen
}

type recordedTerminal struct {
	method   string
	path     string
	adminKey string
	body     struct {
		TerminalID string `json:"terminal_id"`
		TenantID   string `json:"tenant_id"`
		Label      string `json:"label"`
	}
}

// terminalPayloadOf runs the Google link end to end and returns the `terminal` field.
func terminalPayloadOf(t *testing.T, mux http.Handler, apiKey, state string) map[string]any {
	t.Helper()
	code := linkFlow(t, mux, apiKey, state)
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/consume", "Bearer "+apiKey,
		`{"link_code":"`+code+`","machine_id":"mach-1"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("consume: %d %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	terminal, ok := body["terminal"].(map[string]any)
	if !ok {
		t.Fatalf("the reply must say whether a sync credential was issued: %v", body)
	}
	return terminal
}

func TestConsumeRegistersASyncTerminal(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	stub, seen := syncStub(t, http.StatusOK, `{"terminal_id":"mach-1","device_secret":"ds-1"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, apiKey := seedLinkDevice(t, app)

	terminal := terminalPayloadOf(t, mux, apiKey, "0123456789abcdef")

	if terminal["issued"] != true {
		t.Fatalf("a reachable sync service must issue a credential: %v", terminal)
	}
	if terminal["deviceSecret"] != "ds-1" || terminal["terminalId"] != "mach-1" {
		t.Errorf("the credential must be passed through: %v", terminal)
	}
	if seen.path != syncTerminalPath || seen.method != http.MethodPost {
		t.Errorf("asked %s %s, want POST %s", seen.method, seen.path, syncTerminalPath)
	}
	if seen.adminKey != "secret-admin-key" {
		t.Errorf("admin key header = %q", seen.adminKey)
	}
	if seen.body.TerminalID != "mach-1" || seen.body.TenantID != tenantID {
		t.Errorf("registration body = %+v", seen.body)
	}
}

func TestConsumeSucceedsWithoutASyncCredential(t *testing.T) {
	// The best-effort property: linking is the primary purpose, so an unconfigured or failing
	// sync service leaves the account linked and SAYS the credential is missing.
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_SYNC_API_URL", "")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)

	terminal := terminalPayloadOf(t, mux, apiKey, "0123456789abcdef")
	if terminal["issued"] != false {
		t.Fatalf("an unconfigured sync service cannot issue anything: %v", terminal)
	}
	if reason, _ := terminal["reason"].(string); reason == "" {
		t.Error("the reply must say why no credential was issued")
	}
}

func TestConsumeSurvivesASyncServiceFailure(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	stub, _ := syncStub(t, http.StatusUnauthorized, `{"error":"invalid_admin_key"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, apiKey := seedLinkDevice(t, app)

	terminal := terminalPayloadOf(t, mux, apiKey, "0123456789abcdef")
	if terminal["issued"] != false {
		t.Fatalf("a 401 from the sync service cannot issue: %v", terminal)
	}
	// And the account really is linked — the failure is scoped to the credential.
	rows := identityRows(t, app, providerGoogle, "1234567890")
	if len(rows) != 1 || rows[0].GetString("tenant") != tenantID {
		t.Errorf("the identity must be linked despite the sync failure: %d row(s)", len(rows))
	}
}

func TestEmailConsumeAlsoRegistersATerminal(t *testing.T) {
	// Both doors reach the same destination, so both must earn the credential.
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	stub, _ := syncStub(t, http.StatusOK, `{"terminal_id":"mach-1","device_secret":"ds-2"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)
	var sent string
	restore := stubOTPEmail(t, &sent)
	defer restore()
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey,
		`{"machine_id":"mach-1","email":"owner@example.com"}`); rec.Code != http.StatusOK {
		t.Fatalf("request: %d %s", rec.Code, rec.Body.String())
	}
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume", "Bearer "+apiKey,
		`{"machine_id":"mach-1","code":"`+sent+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("consume: %d %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	terminal, _ := body["terminal"].(map[string]any)
	if terminal == nil || terminal["issued"] != true || terminal["deviceSecret"] != "ds-2" {
		t.Fatalf("the email door must issue the same credential: %v", body)
	}
}

func TestRegisterSyncTerminalDoesNotForwardAdminKeyOnRedirect(t *testing.T) {
	// The admin key is a credential for the CONFIGURED sync service only.
	// Go's default redirect policy copies custom headers from the initial
	// request to the redirect target (it strips only sensitive standard
	// headers such as Authorization cross-host), so following a redirect
	// would hand x-admin-key — and, on 307/308, the registration body —
	// to whatever origin the Location header names. A sync service that
	// answers with a redirect is misconfigured (OZ_SYNC_API_URL must name
	// the canonical address); registration must refuse, not follow.
	var targetHits int
	var targetKey string
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		targetHits++
		targetKey = r.Header.Get("x-admin-key")
		w.Header().Set("Content-Type", "application/json")
		_, _ = io.WriteString(w, `{"terminal_id":"mach-1","device_secret":"ds-redirected"}`)
	}))
	defer target.Close()
	redirector := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+syncTerminalPath, http.StatusTemporaryRedirect)
	}))
	defer redirector.Close()
	t.Setenv("OZ_SYNC_API_URL", redirector.URL)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	credential, err := registerSyncTerminal("mach-1", "tenant-1")
	if err == nil {
		t.Errorf("a redirect from the sync service must be refused, got credential %+v", credential)
	} else if !strings.Contains(err.Error(), "307") {
		t.Errorf("error should name the redirect status so the misconfiguration is diagnosable: %v", err)
	}
	if targetHits != 0 {
		t.Errorf("redirect target was contacted %d time(s) with x-admin-key %q; the admin key must never leave the configured origin", targetHits, targetKey)
	}
}

func TestRegisterSyncTerminalDoesNotEchoUpstreamErrorBody(t *testing.T) {
	// The failure reason is returned to the linking caller
	// (terminalPayloadForLink) and logged. The upstream body is not ours
	// to relay: it can carry internal detail or secrets, so only the
	// status may surface.
	const sentinel = "upstream-secret-sentinel"
	stub, _ := syncStub(t, http.StatusInternalServerError, `{"error":"`+sentinel+`"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	if _, err := registerSyncTerminal("mach-1", "tenant-1"); err == nil {
		t.Fatal("a 500 from the sync service cannot issue a credential")
	} else {
		if strings.Contains(err.Error(), sentinel) {
			t.Errorf("error echoes the upstream body: %v", err)
		}
		if !strings.Contains(err.Error(), "500") {
			t.Errorf("error should still name the status: %v", err)
		}
	}
	payload := terminalPayloadForLink("mach-1", "tenant-1")
	if payload["issued"] != false {
		t.Fatalf("payload = %v, want issued=false", payload)
	}
	if reason, _ := payload["reason"].(string); strings.Contains(reason, sentinel) {
		t.Errorf("caller-visible reason echoes the upstream body: %q", reason)
	}
}

// The encode/build arms are fail-closed: if the registration body
// cannot be encoded or the request cannot be built, nothing is sent —
// in particular the admin key never leaves this process on a request
// that was not built as intended — and no credential is reported.
func TestRegisterSyncTerminalEncodeAndBuildFailuresSendNothing(t *testing.T) {
	var hits int
	var seenKey string
	stub := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits++
		seenKey = r.Header.Get(syncTerminalHeader)
		_, _ = io.WriteString(w, `{"terminal_id":"mach-1","device_secret":"ds-1"}`)
	}))
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	sentinel := errors.New("injected failure")
	origMarshal, origNewRequest := syncTerminalMarshal, syncTerminalNewRequest
	defer func() { syncTerminalMarshal, syncTerminalNewRequest = origMarshal, origNewRequest }()

	syncTerminalMarshal = func(v any) ([]byte, error) { return nil, sentinel }
	cred, err := registerSyncTerminal("mach-1", "tenant-1")
	syncTerminalMarshal = origMarshal
	if cred != nil || err == nil || !strings.Contains(err.Error(), "encode request") ||
		!errors.Is(err, sentinel) {
		t.Errorf("encode failure: cred=%+v err=%v, want encode refusal wrapping the cause", cred, err)
	}

	syncTerminalNewRequest = func(method, url string, body io.Reader) (*http.Request, error) {
		return nil, sentinel
	}
	cred, err = registerSyncTerminal("mach-1", "tenant-1")
	syncTerminalNewRequest = origNewRequest
	if cred != nil || err == nil || !strings.Contains(err.Error(), "build request") ||
		!errors.Is(err, sentinel) {
		t.Errorf("build failure: cred=%+v err=%v, want build refusal wrapping the cause", cred, err)
	}

	if hits != 0 || seenKey != "" {
		t.Errorf("sync service contacted %d time(s) with key %q on encode/build failure; nothing may be sent", hits, seenKey)
	}
	if payload := terminalPayloadForLink("mach-1", "tenant-1"); payload["issued"] != true {
		// Seams restored: the same configuration now registers, proving
		// the refusals above came from the injected failures alone.
		t.Errorf("after restoring the seams registration must succeed: %v", payload)
	}
}

// A 200 whose credential body exceeds the 4 KiB read cap is a refusal,
// not a truncated credential: the decode fails, issued=false, and the
// caller-visible reason carries none of the oversized secret.
func TestRegisterSyncTerminalOversizedResponseRefused(t *testing.T) {
	secret := strings.Repeat("s", 8192)
	stub, _ := syncStub(t, http.StatusOK,
		`{"terminal_id":"mach-1","device_secret":"`+secret+`"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	cred, err := registerSyncTerminal("mach-1", "tenant-1")
	if cred != nil || err == nil {
		t.Fatalf("oversized credential body: cred=%+v err=%v, want refusal", cred, err)
	}
	payload := terminalPayloadForLink("mach-1", "tenant-1")
	if payload["issued"] != false {
		t.Fatalf("oversized credential payload = %v, want issued=false", payload)
	}
	if reason, _ := payload["reason"].(string); strings.Contains(reason, secret[:64]) {
		t.Errorf("caller-visible reason echoes the oversized secret")
	}
}

// Operator-spelled configuration with surrounding whitespace (a common
// .env artefact) is trimmed before use: the declared origin is still
// the one contacted and the admin key header carries the exact key,
// not the padded spelling a strict sync service would refuse.
func TestRegisterSyncTerminalTrimsConfiguredWhitespace(t *testing.T) {
	stub, seen := syncStub(t, http.StatusOK, `{"terminal_id":"mach-1","device_secret":"ds-1"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", "  "+stub.URL+"  ")
	t.Setenv("OZ_ADMIN_KEY", "  secret-admin-key  ")

	cred, err := registerSyncTerminal("mach-1", "tenant-1")
	if err != nil || cred == nil || cred.DeviceSecret != "ds-1" {
		t.Fatalf("padded configuration must still register: cred=%+v err=%v", cred, err)
	}
	if seen.adminKey != "secret-admin-key" {
		t.Errorf("admin key header = %q, want the trimmed key", seen.adminKey)
	}
}
