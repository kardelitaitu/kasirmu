package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"sync"
	"testing"
	"time"
)

func TestPairingStartAndPollPending(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// 1. Start pairing without machine_id -> 400
	rec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "", `{"device_name":"Tablet"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for missing machine_id, got %d", rec.Code)
	}

	// 2. Start pairing valid -> 200
	rec = doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "", `{"machine_id":"tablet-01","device_name":"Front Counter Tablet"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 for pairing start, got %d: %s", rec.Code, rec.Body.String())
	}

	var startResp struct {
		Code      string `json:"code"`
		PollToken string `json:"poll_token"`
		ExpiresAt string `json:"expires_at"`
		QrURL     string `json:"qr_url"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &startResp); err != nil {
		t.Fatalf("failed to decode start response: %v", err)
	}

	if len(normalizePairingCode(startResp.Code)) != 8 {
		t.Fatalf("expected 8-char normalized pairing code, got %q", startResp.Code)
	}
	if startResp.PollToken == "" {
		t.Fatal("expected non-empty poll_token")
	}
	if startResp.QrURL == "" {
		t.Fatal("expected non-empty qr_url")
	}

	// 3. Poll while pending -> returns { "status": "pending" }
	pollRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "", `{"poll_token":"`+startResp.PollToken+`"}`)
	if pollRec.Code != http.StatusOK {
		t.Fatalf("expected 200 for poll, got %d: %s", pollRec.Code, pollRec.Body.String())
	}
	var pollResp struct {
		Status string `json:"status"`
	}
	if err := json.Unmarshal(pollRec.Body.Bytes(), &pollResp); err != nil {
		t.Fatalf("failed to decode poll response: %v", err)
	}
	if pollResp.Status != "pending" {
		t.Fatalf("expected status 'pending', got %q", pollResp.Status)
	}

	// 4. Poll with invalid token -> 404
	invalidPoll := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "", `{"poll_token":"non-existent-token"}`)
	if invalidPoll.Code != http.StatusNotFound {
		t.Fatalf("expected 404 for invalid poll token, got %d", invalidPoll.Code)
	}
}

func TestPairingClaimAndPollClaimed(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// Seed a tenant with a web session
	email := "operator@kasir.mu"
	tenantID, webToken := seedDashboardTenant(t, app, email)

	// Start pairing
	startRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "", `{"machine_id":"tablet-front","device_name":"Counter 1"}`)
	if startRec.Code != http.StatusOK {
		t.Fatalf("start pairing failed: %d %s", startRec.Code, startRec.Body.String())
	}
	var startResp struct {
		Code      string `json:"code"`
		PollToken string `json:"poll_token"`
	}
	_ = json.Unmarshal(startRec.Body.Bytes(), &startResp)

	// Claim without auth -> 401
	unauthClaim := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "", `{"code":"`+startResp.Code+`"}`)
	if unauthClaim.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for unauthenticated claim, got %d", unauthClaim.Code)
	}

	// Claim with invalid code -> 400
	badCodeClaim := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+webToken, `{"code":"ZZZZ-9999"}`)
	if badCodeClaim.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for bad pairing code, got %d", badCodeClaim.Code)
	}

	// Claim with valid code (and test transcription tolerance: lowercase, spaces)
	formattedCode := "  " + startResp.Code + "  "
	claimRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+webToken, `{"code":"`+formattedCode+`"}`)
	if claimRec.Code != http.StatusOK {
		t.Fatalf("claim failed: %d %s", claimRec.Code, claimRec.Body.String())
	}
	var claimResp struct {
		Status   string `json:"status"`
		TenantID string `json:"tenant_id"`
	}
	_ = json.Unmarshal(claimRec.Body.Bytes(), &claimResp)
	if claimResp.Status != "claimed" || claimResp.TenantID != tenantID {
		t.Fatalf("unexpected claim response: %+v", claimResp)
	}

	// Re-claiming the same code -> 400 (already used)
	reclaim := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+webToken, `{"code":"`+startResp.Code+`"}`)
	if reclaim.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for reclaiming used code, got %d", reclaim.Code)
	}

	// Poll after claim -> returns claimed details + terminal credentials (idempotent)
	for i := 0; i < 2; i++ {
		pollRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "", `{"poll_token":"`+startResp.PollToken+`"}`)
		if pollRec.Code != http.StatusOK {
			t.Fatalf("poll attempt %d failed: %d %s", i+1, pollRec.Code, pollRec.Body.String())
		}
		var claimedPoll struct {
			Status   string         `json:"status"`
			TenantID string         `json:"tenant_id"`
			Email    string         `json:"email"`
			Terminal map[string]any `json:"terminal"`
		}
		if err := json.Unmarshal(pollRec.Body.Bytes(), &claimedPoll); err != nil {
			t.Fatalf("failed to decode claimed poll response: %v", err)
		}
		if claimedPoll.Status != "claimed" {
			t.Fatalf("expected status 'claimed', got %q", claimedPoll.Status)
		}
		if claimedPoll.TenantID != tenantID {
			t.Fatalf("expected tenant_id %q, got %q", tenantID, claimedPoll.TenantID)
		}
		if claimedPoll.Email != email {
			t.Fatalf("expected email %q, got %q", email, claimedPoll.Email)
		}
		if claimedPoll.Terminal == nil {
			t.Fatal("expected non-nil terminal payload")
		}
	}
}

func TestPairingClaimViaAdminKey(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	email := "merchant@kasir.mu"
	tenantID, _ := seedDashboardTenant(t, app, email)

	startRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "", `{"machine_id":"tablet-pos-admin","device_name":"Admin Paired"}`)
	if startRec.Code != http.StatusOK {
		t.Fatalf("start pairing failed: %d %s", startRec.Code, startRec.Body.String())
	}
	var startResp struct {
		Code      string `json:"code"`
		PollToken string `json:"poll_token"`
	}
	_ = json.Unmarshal(startRec.Body.Bytes(), &startResp)

	// Claim via admin key without tenant_id -> 400
	noTenantClaim := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer secret-admin-key", `{"code":"`+startResp.Code+`"}`)
	if noTenantClaim.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 when admin claims without tenant_id, got %d", noTenantClaim.Code)
	}

	// Claim via admin key with tenant_id -> 200
	adminClaim := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer secret-admin-key", `{"code":"`+startResp.Code+`","tenant_id":"`+tenantID+`"}`)
	if adminClaim.Code != http.StatusOK {
		t.Fatalf("admin claim failed: %d %s", adminClaim.Code, adminClaim.Body.String())
	}

	// Poll returns claimed
	pollRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "", `{"poll_token":"`+startResp.PollToken+`"}`)
	if pollRec.Code != http.StatusOK {
		t.Fatalf("poll failed: %d %s", pollRec.Code, pollRec.Body.String())
	}
	var pollResp struct {
		Status   string `json:"status"`
		TenantID string `json:"tenant_id"`
	}
	_ = json.Unmarshal(pollRec.Body.Bytes(), &pollResp)
	if pollResp.Status != "claimed" || pollResp.TenantID != tenantID {
		t.Fatalf("unexpected poll response: %+v", pollResp)
	}
}

func TestPairingCrockfordNormalization(t *testing.T) {
	// 'O' and '0' map to '0', 'I', 'L', '1' map to '1', hyphens and spaces stripped
	raw := "o1-il-0x"
	got := normalizePairingCode(raw)
	want := "01110X"
	if got != want {
		t.Fatalf("normalizePairingCode(%q) = %q, want %q", raw, got, want)
	}
}

func TestPairingSessionExpiry(t *testing.T) {
	store := &pairingStore{
		byCode:  make(map[string]*pairingSession),
		byToken: make(map[string]*pairingSession),
		max:     10,
	}

	expiredSession := &pairingSession{
		Code:      "ABCD-1234",
		PollToken: "poll-expired",
		ExpiresAt: time.Now().Add(-1 * time.Minute),
		Status:    "pending",
	}
	store.put(expiredSession)

	// getByCode on expired session returns nil, false
	if _, ok := store.getByCode("ABCD-1234"); ok {
		t.Fatal("expected expired session to not be found by code")
	}

	// getByToken on expired session returns nil, false
	if _, ok := store.getByToken("poll-expired"); ok {
		t.Fatal("expected expired session to not be found by token")
	}
}

// TestPairingConcurrentClaimsRegisterTerminalOnce pins that a refused
// concurrent claim must not mutate sync-terminal state. Two tenants race
// to claim the same code while terminal registration is slow: exactly one
// claim may win, and the sync service must see exactly one registration —
// for the winner. A losing registration would reassign/rotate the
// terminal secret after the winner's payload was issued, stranding the
// tablet with a stale credential bound to the wrong tenant.
func TestPairingConcurrentClaimsRegisterTerminalOnce(t *testing.T) {
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	var mu sync.Mutex
	var registeredTenants []string
	stub := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var body struct {
			TenantID string `json:"tenant_id"`
		}
		_ = json.NewDecoder(r.Body).Decode(&body)
		mu.Lock()
		registeredTenants = append(registeredTenants, body.TenantID)
		mu.Unlock()
		// Hold the registration open so both claims overlap in flight.
		time.Sleep(300 * time.Millisecond)
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"terminal_id":"tablet-race","device_secret":"ds-race"}`))
	}))
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)

	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantA, _ := seedDashboardTenant(t, app, "racer-a@kasir.mu")
	tenantB, _ := seedDashboardTenant(t, app, "racer-b@kasir.mu")
	// seedDashboardTenant issues a shared session token, so give each
	// racer its own session or both claims would resolve to one tenant.
	tokenA, tokenB := "pairing-racer-a-token", "pairing-racer-b-token"
	webOtpStore.createSession(hashWebToken(tokenA), tenantA)
	webOtpStore.createSession(hashWebToken(tokenB), tenantB)

	startRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "", `{"machine_id":"tablet-race"}`)
	if startRec.Code != http.StatusOK {
		t.Fatalf("start pairing failed: %d %s", startRec.Code, startRec.Body.String())
	}
	var startResp struct {
		Code      string `json:"code"`
		PollToken string `json:"poll_token"`
	}
	if err := json.Unmarshal(startRec.Body.Bytes(), &startResp); err != nil {
		t.Fatalf("decode start response: %v", err)
	}

	codes := make(chan int, 2)
	for _, token := range []string{tokenA, tokenB} {
		go func(token string) {
			rec := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+token,
				`{"code":"`+startResp.Code+`"}`)
			codes <- rec.Code
		}(token)
	}
	wins, refusals := 0, 0
	for i := 0; i < 2; i++ {
		switch code := <-codes; code {
		case http.StatusOK:
			wins++
		case http.StatusBadRequest:
			refusals++
		default:
			t.Fatalf("unexpected claim status %d", code)
		}
	}
	if wins != 1 || refusals != 1 {
		t.Fatalf("expected one winning and one refused claim, got %d wins / %d refusals", wins, refusals)
	}

	mu.Lock()
	registrations := append([]string(nil), registeredTenants...)
	mu.Unlock()
	if len(registrations) != 1 {
		t.Fatalf("sync terminal registered %d times (%v), want exactly once for the winning claim",
			len(registrations), registrations)
	}
	if registrations[0] != tenantA && registrations[0] != tenantB {
		t.Fatalf("terminal registered for unexpected tenant %q", registrations[0])
	}

	pollRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "",
		`{"poll_token":"`+startResp.PollToken+`"}`)
	if pollRec.Code != http.StatusOK {
		t.Fatalf("poll failed: %d %s", pollRec.Code, pollRec.Body.String())
	}
	var pollResp struct {
		Status   string `json:"status"`
		TenantID string `json:"tenant_id"`
	}
	if err := json.Unmarshal(pollRec.Body.Bytes(), &pollResp); err != nil {
		t.Fatalf("decode poll response: %v", err)
	}
	if pollResp.Status != "claimed" || pollResp.TenantID != registrations[0] {
		t.Fatalf("poll = %+v, want claimed for registered tenant %q", pollResp, registrations[0])
	}
}

// TestPairingClaimRefusesNonActiveTenant pins that a suspended tenant
// cannot claim a pairing code on either auth branch (web session issued
// before suspension, or admin key naming the tenant): claim registers a
// sync terminal and hands its device secret to the tablet, so it is a
// credential-issuing door like desktop-link consume and exchange
// consume, which both refuse non-active accounts. The refusal must land
// before the code is reserved, so a reactivated tenant can still claim
// the same code inside its TTL and no terminal is registered meanwhile.
func TestPairingClaimRefusesNonActiveTenant(t *testing.T) {
	var mu sync.Mutex
	registrations := 0
	stub := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		registrations++
		mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"terminal_id":"tablet-susp","device_secret":"ds-susp"}`))
	}))
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)

	app, mux := dashboardMux(t)
	defer app.Cleanup()
	// After dashboardMux: setupDirectApp installs its own admin key env.
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenantID, webToken := seedDashboardTenant(t, app, "suspended-pair@kasir.mu")

	// Suspend after the web session was issued: the session still
	// resolves, so only an explicit status check can refuse the claim.
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("load tenant: %v", err)
	}
	tenant.Set("status", "suspended")
	if err := app.Save(tenant); err != nil {
		t.Fatalf("suspend tenant: %v", err)
	}

	startRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "", `{"machine_id":"tablet-susp"}`)
	if startRec.Code != http.StatusOK {
		t.Fatalf("start pairing failed: %d %s", startRec.Code, startRec.Body.String())
	}
	var startResp struct {
		Code      string `json:"code"`
		PollToken string `json:"poll_token"`
	}
	if err := json.Unmarshal(startRec.Body.Bytes(), &startResp); err != nil {
		t.Fatalf("decode start response: %v", err)
	}

	webClaim := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+webToken,
		`{"code":"`+startResp.Code+`"}`)
	if webClaim.Code != http.StatusForbidden {
		t.Fatalf("suspended tenant web claim: expected 403, got %d: %s", webClaim.Code, webClaim.Body.String())
	}

	adminClaim := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+os.Getenv("OZ_ADMIN_KEY"),
		`{"code":"`+startResp.Code+`","tenant_id":"`+tenantID+`"}`)
	if adminClaim.Code != http.StatusForbidden {
		t.Fatalf("suspended tenant admin claim: expected 403, got %d: %s", adminClaim.Code, adminClaim.Body.String())
	}

	mu.Lock()
	gotRegistrations := registrations
	mu.Unlock()
	if gotRegistrations != 0 {
		t.Fatalf("sync terminal registered %d times for a suspended tenant, want 0", gotRegistrations)
	}

	// The code must not be burned by the refusals: poll still pending.
	pollRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "",
		`{"poll_token":"`+startResp.PollToken+`"}`)
	var pollResp struct {
		Status string `json:"status"`
	}
	if err := json.Unmarshal(pollRec.Body.Bytes(), &pollResp); err != nil {
		t.Fatalf("decode poll response: %v", err)
	}
	if pollRec.Code != http.StatusOK || pollResp.Status != "pending" {
		t.Fatalf("poll after refused claims = %d %+v, want 200 pending", pollRec.Code, pollResp)
	}

	// Reactivation restores claimability of the same code.
	tenant.Set("status", "active")
	if err := app.Save(tenant); err != nil {
		t.Fatalf("reactivate tenant: %v", err)
	}
	claimRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+webToken,
		`{"code":"`+startResp.Code+`"}`)
	if claimRec.Code != http.StatusOK {
		t.Fatalf("claim after reactivation: expected 200, got %d: %s", claimRec.Code, claimRec.Body.String())
	}
}

// TestPairingPollRefusesNonActiveTenant pins that poll — the door that
// actually delivers the sync-terminal device secret to the tablet —
// re-checks tenant status at delivery time. Claim already refuses a
// non-active tenant, but a suspension landing between claim and poll
// (inside the session TTL) must not still hand over the credential,
// exactly as desktop-link consume and exchange consume refuse at
// their delivery doors. The refusal must disclose neither the secret
// nor the tenant identity, and must not burn the session: a tenant
// reactivated inside the TTL can still poll the same token.
func TestPairingPollRefusesNonActiveTenant(t *testing.T) {
	stub := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"terminal_id":"tablet-poll","device_secret":"ds-poll-secret"}`))
	}))
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)

	app, mux := dashboardMux(t)
	defer app.Cleanup()
	// After dashboardMux: setupDirectApp installs its own admin key env;
	// registerSyncTerminal needs it to reach the stub and mint the secret.
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenantID, webToken := seedDashboardTenant(t, app, "poll-suspend@kasir.mu")

	startRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "", `{"machine_id":"tablet-poll"}`)
	if startRec.Code != http.StatusOK {
		t.Fatalf("start pairing failed: %d %s", startRec.Code, startRec.Body.String())
	}
	var startResp struct {
		Code      string `json:"code"`
		PollToken string `json:"poll_token"`
	}
	if err := json.Unmarshal(startRec.Body.Bytes(), &startResp); err != nil {
		t.Fatalf("decode start response: %v", err)
	}

	// Claim while active: the terminal credential is registered and
	// attached to the session, awaiting poll delivery.
	claimRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+webToken,
		`{"code":"`+startResp.Code+`"}`)
	if claimRec.Code != http.StatusOK {
		t.Fatalf("claim failed: %d %s", claimRec.Code, claimRec.Body.String())
	}

	// Suspend between claim and poll.
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("load tenant: %v", err)
	}
	tenant.Set("status", "suspended")
	if err := app.Save(tenant); err != nil {
		t.Fatalf("suspend tenant: %v", err)
	}

	pollRec := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "",
		`{"poll_token":"`+startResp.PollToken+`"}`)
	if pollRec.Code != http.StatusForbidden {
		t.Fatalf("poll for suspended tenant: expected 403, got %d: %s", pollRec.Code, pollRec.Body.String())
	}
	for _, leak := range []string{"ds-poll-secret", "poll-suspend@kasir.mu", tenantID} {
		if strings.Contains(pollRec.Body.String(), leak) {
			t.Fatalf("poll refusal leaked %q: %s", leak, pollRec.Body.String())
		}
	}

	// Reactivation inside the TTL restores delivery on the same token.
	tenant.Set("status", "active")
	if err := app.Save(tenant); err != nil {
		t.Fatalf("reactivate tenant: %v", err)
	}
	pollRec = doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "",
		`{"poll_token":"`+startResp.PollToken+`"}`)
	if pollRec.Code != http.StatusOK {
		t.Fatalf("poll after reactivation: expected 200, got %d: %s", pollRec.Code, pollRec.Body.String())
	}
	var pollResp struct {
		Status   string         `json:"status"`
		TenantID string         `json:"tenant_id"`
		Terminal map[string]any `json:"terminal"`
	}
	if err := json.Unmarshal(pollRec.Body.Bytes(), &pollResp); err != nil {
		t.Fatalf("decode poll response: %v", err)
	}
	if pollResp.Status != "claimed" || pollResp.TenantID != tenantID || pollResp.Terminal == nil {
		t.Fatalf("poll after reactivation = %+v, want claimed with terminal for %q", pollResp, tenantID)
	}
}
