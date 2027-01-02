package main

// Tests for LSE-11 phase A: recovery-code-gated api_key rotation.
//
// Covered here:
//   - the full happy cycle: activate → re-activate without api_key
//     (recovery_required, no rotation) → /recover (code emailed, stubbed)
//     → activate with the code (rotated api_key returned, owner notified)
//   - the 24h rotation cooldown still applying to code-backed rotations
//   - /recover refusing a key that isn't activated by the email's tenant
//   - activation refusing a wrong/expired recovery code (and not rotating)
//
// The email senders are package vars (sendLicenseRecoveryEmail,
// sendAPIKeyRotationNotice) and are stubbed per test with defer restore.

import (
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/tests"
)

// runRecoveryActivation posts one /activate request and decodes the JSON
// response. Returns the status code and parsed body.
func runRecoveryActivation(t *testing.T, mux http.Handler, key, email, machineID, recoveryCode string) (int, map[string]any) {
	t.Helper()
	body := fmt.Sprintf(`{
		"key": "%s",
		"email": "%s",
		"machine_id": "%s",
		"recovery_code": "%s"
	}`, key, email, machineID, recoveryCode)
	req := httptest.NewRequest("POST", "/api/v1/license/activate", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("failed to parse activation response (%d): %s", rec.Code, rec.Body.String())
	}
	return rec.Code, resp
}

func TestLicenseRecovery_FullCycle(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	const (
		email = "recovercycle001@example.com"
		key1  = "OZ-RECOVER-CYCLE1"
	)

	seedLicenseKey(t, app, key1, "pro", "unused", "2099-12-31 23:59:59.000Z")

	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	var sentRecoveryCodes []string
	var sentRotationNotices []string
	origRecover := sendLicenseRecoveryEmail
	origNotice := sendAPIKeyRotationNotice
	sendLicenseRecoveryEmail = func(to, code string) error {
		sentRecoveryCodes = append(sentRecoveryCodes, code)
		return nil
	}
	sendAPIKeyRotationNotice = func(to string) error {
		sentRotationNotices = append(sentRotationNotices, to)
		return nil
	}
	defer func() {
		sendLicenseRecoveryEmail = origRecover
		sendAPIKeyRotationNotice = origNotice
	}()

	// ── Step 1: first activation issues the original api_key ──
	code1, resp1 := runRecoveryActivation(t, mux, key1, email, "recoverymac0001", "")
	if code1 != http.StatusOK {
		t.Fatalf("first activation: expected 200, got %d: %v", code1, resp1)
	}
	origAPIKey, _ := resp1["api_key"].(string)
	if origAPIKey == "" {
		t.Fatal("first activation must issue an api_key")
	}

	// ── Step 2: re-activation without api_key → recovery_required ──
	resetRateLimiters()
	code2, resp2 := runRecoveryActivation(t, mux, key1, email, "recoverymac0002", "")
	if code2 != http.StatusOK {
		t.Fatalf("no-key re-activation: expected 200, got %d: %v", code2, resp2)
	}
	if _, ok := resp2["api_key"]; ok {
		t.Errorf("api_key must NOT be re-emitted without a recovery code: %v", resp2["api_key"])
	}
	if rot, ok := resp2["api_key_rotation"].(map[string]any); !ok || rot["status"] != "recovery_required" {
		t.Fatalf("expected api_key_rotation.status=recovery_required, got %v", resp2["api_key_rotation"])
	}
	if len(sentRecoveryCodes) != 0 {
		t.Errorf("no recovery email may be sent by /activate itself, got %d", len(sentRecoveryCodes))
	}

	// ── Step 3: /recover emails a code to the tenant ──────────
	resetRateLimiters()
	recBody := fmt.Sprintf(`{"email": "%s", "key": "%s"}`, email, key1)
	recReq := httptest.NewRequest("POST", "/api/v1/license/recover", strings.NewReader(recBody))
	recReq.Header.Set("Content-Type", "application/json")
	recRec := httptest.NewRecorder()
	mux.ServeHTTP(recRec, recReq)
	if recRec.Code != http.StatusOK {
		t.Fatalf("recover: expected 200, got %d: %s", recRec.Code, recRec.Body.String())
	}
	if len(sentRecoveryCodes) != 1 {
		t.Fatalf("expected exactly 1 recovery code emailed, got %d", len(sentRecoveryCodes))
	}
	recoveryCode := sentRecoveryCodes[0]
	if len(recoveryCode) != 6 {
		t.Errorf("expected a 6-digit recovery code, got %q", recoveryCode)
	}

	// ── Step 4: activate WITH the code → rotated api_key ──────
	// (No resetRateLimiters here: it would wipe webOtpStore.codes. The IP
	// budget has room — steps 1–3 used 3 of 5 tokens.)
	code4, resp4 := runRecoveryActivation(t, mux, key1, email, "recoverymac0002", recoveryCode)
	if code4 != http.StatusOK {
		t.Fatalf("code-backed re-activation: expected 200, got %d: %v", code4, resp4)
	}
	newAPIKey, ok := resp4["api_key"].(string)
	if !ok || newAPIKey == "" {
		t.Fatalf("expected a rotated api_key, got %v", resp4["api_key"])
	}
	if newAPIKey == origAPIKey {
		t.Error("rotated api_key must differ from the original")
	}
	if len(sentRotationNotices) != 1 || sentRotationNotices[0] != email {
		t.Errorf("expected exactly 1 rotation notice to %q, got %v", email, sentRotationNotices)
	}

	// The rotated key must actually authenticate /status.
	tenant, err := app.FindFirstRecordByData("tenants", "email", email)
	if err != nil || tenant == nil {
		t.Fatalf("tenant lookup failed: %v", err)
	}
	if !verifyAPIKey(tenant.GetString("api_key"), newAPIKey) {
		t.Error("stored api_key hash must verify against the rotated key")
	}
	if verifyAPIKey(tenant.GetString("api_key"), origAPIKey) {
		t.Error("the original api_key must no longer verify after rotation")
	}

	// ── Step 5: a SECOND code-backed rotation inside 24h → 429 ──
	// resetIPBudget clears only the per-IP bucket: the recovery code stored
	// below must survive, and the 24h rotation cooldown from step 4 must
	// still be active for the 429.
	resetIPBudget()
	recReq2 := httptest.NewRequest("POST", "/api/v1/license/recover", strings.NewReader(recBody))
	recReq2.Header.Set("Content-Type", "application/json")
	recRec2 := httptest.NewRecorder()
	mux.ServeHTTP(recRec2, recReq2)
	if recRec2.Code != http.StatusOK {
		t.Fatalf("second recover: expected 200, got %d: %s", recRec2.Code, recRec2.Body.String())
	}
	if len(sentRecoveryCodes) != 2 {
		t.Fatalf("expected 2 recovery codes total, got %d", len(sentRecoveryCodes))
	}
	code5, resp5 := runRecoveryActivation(t, mux, key1, email, "recoverymac0003", sentRecoveryCodes[1])
	if code5 != http.StatusTooManyRequests {
		t.Fatalf("second rotation inside 24h: expected 429, got %d: %v", code5, resp5)
	}
	if _, ok := resp5["retry_after"]; !ok {
		t.Error("expected retry_after in the cooldown response")
	}
	if _, ok := resp5["api_key"]; ok {
		t.Error("api_key must NOT be re-emitted while the rotation cooldown is active")
	}
}

func TestLicenseRecover_BadKey(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedLicenseKey(t, app, "OZ-RECOVER-KEY01", "pro", "unused", "2099-12-31 23:59:59.000Z")

	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	var sent []string
	orig := sendLicenseRecoveryEmail
	sendLicenseRecoveryEmail = func(to, code string) error {
		sent = append(sent, code)
		return nil
	}
	defer func() { sendLicenseRecoveryEmail = orig }()

	// Unknown key: generic 401, no email.
	body := `{"email": "recoverbad001@example.com", "key": "OZ-RECOVER-NOPE"}`
	req := httptest.NewRequest("POST", "/api/v1/license/recover", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("unknown key: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid or already used license key") {
		t.Errorf("expected the generic no-enumeration message, got: %s", rec.Body.String())
	}
	if len(sent) != 0 {
		t.Errorf("no recovery email may be sent for an unproven caller, got %d", len(sent))
	}
}

func TestActivate_RecoveryCodeWrong(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	const (
		email = "recoverwrong001@example.com"
		key1  = "OZ-RECOVER-WRONG1"
	)
	seedLicenseKey(t, app, key1, "pro", "unused", "2099-12-31 23:59:59.000Z")

	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	code1, resp1 := runRecoveryActivation(t, mux, key1, email, "recoverwrongmc1", "")
	if code1 != http.StatusOK {
		t.Fatalf("first activation: expected 200, got %d: %v", code1, resp1)
	}

	resetRateLimiters()
	// A wrong code must be refused AND must not rotate anything.
	code2, resp2 := runRecoveryActivation(t, mux, key1, email, "recoverwrongmc1", "000001")
	if code2 != http.StatusUnauthorized {
		t.Fatalf("wrong recovery code: expected 401, got %d: %v", code2, resp2)
	}
	if !strings.Contains(recBody(resp2), "invalid or expired recovery code") {
		t.Errorf("expected the invalid-code message, got: %s", recBody(resp2))
	}
	if _, ok := resp2["api_key"]; ok {
		t.Error("api_key must NOT be re-emitted for a wrong recovery code")
	}

	// And the tenant's stored api_key is untouched.
	tenant, err := app.FindFirstRecordByData("tenants", "email", email)
	if err != nil || tenant == nil {
		t.Fatalf("tenant lookup failed: %v", err)
	}
	origAPIKey, _ := resp1["api_key"].(string)
	if !verifyAPIKey(tenant.GetString("api_key"), origAPIKey) {
		t.Error("a failed recovery attempt must not invalidate the existing api_key")
	}
}

// recBody re-encodes a parsed response map for substring assertions.
func recBody(resp map[string]any) string {
	b, _ := json.Marshal(resp)
	return string(b)
}

// ── Wave 2 slice G: refusal, rate-limit and delivery arms ───────────

// seedRecoverTenantKey seeds a tenant and a license key in the given
// status with activated_by pointing at that tenant, returning the email.
func seedRecoverTenantKey(t *testing.T, app *tests.TestApp, tenantID, key, status string) string {
	t.Helper()
	seedTenant(t, app, tenantID, tenantID+"apikey", "active")
	seedLicenseKey(t, app, key, "pro", status, "2099-12-31 23:59:59.000Z")
	rec, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil || rec == nil {
		t.Fatalf("seeded key %q not found: %v", key, err)
	}
	rec.Set("activated_by", []string{tenantID})
	if err := app.Save(rec); err != nil {
		t.Fatalf("failed to set activated_by for %q: %v", key, err)
	}
	return strings.ToLower(tenantID + "@example.com")
}

func postRecover(t *testing.T, mux http.Handler, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest("POST", "/api/v1/license/recover", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	return rec
}

// TestLicenseRecover_Refusals pins every no-enumeration refusal: malformed
// or incomplete bodies are 400, and every ownership mismatch — unknown
// email, unknown key, key not yet activated, key activated by a different
// tenant, revoked key — answers the identical generic 401, sends no
// email, and stores no code.
func TestLicenseRecover_Refusals(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	ownerEmail := seedRecoverTenantKey(t, app, "recoverowner001", "OZ-RECOVER-OWN1", "activated")
	otherEmail := seedRecoverTenantKey(t, app, "recoverother001", "OZ-RECOVER-OTH1", "activated")
	seedRecoverTenantKey(t, app, "recoverunused01", "OZ-RECOVER-UNU1", "unused")
	seedRecoverTenantKey(t, app, "recoverrevoked1", "OZ-RECOVER-REV1", "revoked")

	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	sent := 0
	orig := sendLicenseRecoveryEmail
	sendLicenseRecoveryEmail = func(to, code string) error { sent++; return nil }
	defer func() { sendLicenseRecoveryEmail = orig }()

	for _, body := range []string{
		`not json`,
		`{}`,
		`{"email":"` + ownerEmail + `"}`,
		`{"key":"OZ-RECOVER-OWN1"}`,
		`{"email":"   ","key":"OZ-RECOVER-OWN1"}`,
		`{"email":"` + ownerEmail + `","key":"  "}`,
		// Oversized body: the 16KB cap must refuse before any lookup.
		`{"email":"` + ownerEmail + `","key":"OZ-RECOVER-OWN1","pad":"` + strings.Repeat("x", 17*1024) + `"}`,
	} {
		resetRateLimiters()
		rec := postRecover(t, mux, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("body %.40q: expected 400, got %d: %s", body, rec.Code, rec.Body.String())
		}
	}

	for _, tc := range []struct{ name, email, key string }{
		{"unknown email, real key", "nobody@example.com", "OZ-RECOVER-OWN1"},
		{"known email, unknown key", ownerEmail, "OZ-RECOVER-NOPE"},
		{"key not yet activated", "recoverunused01@example.com", "OZ-RECOVER-UNU1"},
		{"key activated by another tenant", ownerEmail, "OZ-RECOVER-OTH1"},
		{"revoked key", "recoverrevoked1@example.com", "OZ-RECOVER-REV1"},
		{"other tenant email with owner key", otherEmail, "OZ-RECOVER-OWN1"},
	} {
		resetRateLimiters()
		rec := postRecover(t, mux, fmt.Sprintf(`{"email":%q,"key":%q}`, tc.email, tc.key))
		if rec.Code != http.StatusUnauthorized {
			t.Errorf("%s: expected 401, got %d: %s", tc.name, rec.Code, rec.Body.String())
			continue
		}
		if !strings.Contains(rec.Body.String(), "invalid or already used license key") {
			t.Errorf("%s: expected the generic message, got %s", tc.name, rec.Body.String())
		}
	}
	if sent != 0 {
		t.Errorf("no recovery email may be sent for any refusal, got %d", sent)
	}
	webOtpStore.mu.Lock()
	stored := len(webOtpStore.codes)
	webOtpStore.mu.Unlock()
	if stored != 0 {
		t.Errorf("no recovery code may be stored for any refusal, got %d", stored)
	}
}

// TestLicenseRecover_RateLimits pins both budgets and their order: the
// per-email budget (3/15min) refuses the 4th request for the same inbox
// while a different inbox still gets through, and the shared per-IP
// bucket (5/hr) then refuses everyone — probing cannot bypass either.
func TestLicenseRecover_RateLimits(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	ownerEmail := seedRecoverTenantKey(t, app, "recoverlimit001", "OZ-RECOVER-LIM1", "activated")
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	sent := 0
	orig := sendLicenseRecoveryEmail
	sendLicenseRecoveryEmail = func(to, code string) error { sent++; return nil }
	defer func() { sendLicenseRecoveryEmail = orig }()

	body := fmt.Sprintf(`{"email":%q,"key":"OZ-RECOVER-LIM1"}`, ownerEmail)
	for i := 0; i < 3; i++ {
		if rec := postRecover(t, mux, body); rec.Code != http.StatusOK {
			t.Fatalf("request %d: expected 200, got %d: %s", i+1, rec.Code, rec.Body.String())
		}
	}
	// 4th for the same email: per-email budget.
	rec := postRecover(t, mux, body)
	if rec.Code != http.StatusTooManyRequests ||
		!strings.Contains(rec.Body.String(), "too many recovery requests") {
		t.Fatalf("4th same-email request: expected per-email 429, got %d: %s", rec.Code, rec.Body.String())
	}
	if sent != 3 {
		t.Errorf("rate-limited request must not email a code, sent=%d", sent)
	}
	// A different inbox is not bound by the first inbox's budget (this is
	// the 5th IP token, so it reaches the ownership check and 401s).
	rec = postRecover(t, mux, `{"email":"someoneelse@example.com","key":"OZ-RECOVER-LIM1"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("different email: expected 401 past the per-email budget, got %d: %s", rec.Code, rec.Body.String())
	}
	// The IP bucket (5/hr) is now empty: even a valid owner is refused.
	rec = postRecover(t, mux, body)
	if rec.Code != http.StatusTooManyRequests ||
		!strings.Contains(rec.Body.String(), "rate limit exceeded") {
		t.Fatalf("IP-exhausted request: expected IP 429, got %d: %s", rec.Code, rec.Body.String())
	}
}

// TestLicenseRecover_SendFailureDeletesCode: a failed delivery must not
// leave an orphan code behind, and a retry after the relay recovers
// succeeds — with the email/key normalized (case + surrounding space)
// before lookup and delivery.
func TestLicenseRecover_SendFailureDeletesCode(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	ownerEmail := seedRecoverTenantKey(t, app, "recoversendfail", "OZ-RECOVER-SND1", "activated")
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	orig := sendLicenseRecoveryEmail
	defer func() { sendLicenseRecoveryEmail = orig }()
	sendLicenseRecoveryEmail = func(to, code string) error {
		return errors.New("smtp relay down (simulated)")
	}

	body := fmt.Sprintf(`{"email":"  %s  ","key":"  OZ-RECOVER-SND1  "}`, strings.ToUpper(ownerEmail))
	rec := postRecover(t, mux, body)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("send failure: expected 500, got %d: %s", rec.Code, rec.Body.String())
	}
	webOtpStore.mu.Lock()
	_, stored := webOtpStore.codes[otpCodeKey(purposeLogin, ownerEmail)]
	webOtpStore.mu.Unlock()
	if stored {
		t.Error("a failed delivery must delete the stored code (no orphan)")
	}

	var deliveredTo, deliveredCode string
	sendLicenseRecoveryEmail = func(to, code string) error {
		deliveredTo, deliveredCode = to, code
		return nil
	}
	rec = postRecover(t, mux, body)
	if rec.Code != http.StatusOK {
		t.Fatalf("retry after relay recovery: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	if deliveredTo != ownerEmail {
		t.Errorf("code must be emailed to the normalized owner address, got %q", deliveredTo)
	}
	if len(deliveredCode) != 6 {
		t.Errorf("expected a 6-digit code, got %q", deliveredCode)
	}
	webOtpStore.mu.Lock()
	entry, stored := webOtpStore.codes[otpCodeKey(purposeLogin, ownerEmail)]
	webOtpStore.mu.Unlock()
	if !stored || entry == nil || entry.hash != hashOtpCode(deliveredCode) {
		t.Error("the emailed code's hash must be the stored recovery code")
	}
}

// TestSendLicenseRecoveryEmailSMTP_ConfigAndDelivery exercises the real
// SMTP sender (the handler tests stub it): unconfigured host is an
// error, a configured relay receives the rendered code email with the
// default From, and a relay refusal propagates as an error.
func TestSendLicenseRecoveryEmailSMTP_ConfigAndDelivery(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "")
	if err := sendLicenseRecoveryEmailSMTP("owner@example.com", "123456"); err == nil ||
		!strings.Contains(err.Error(), "OZ_SMTP_HOST") {
		t.Fatalf("unconfigured SMTP must error naming OZ_SMTP_HOST, got %v", err)
	}

	addr, captures := runSMTPServer(t, nil, false, testTLSCertPtr(t))
	_, port, _ := net.SplitHostPort(addr)
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "")

	if err := sendLicenseRecoveryEmailSMTP("owner@example.com", "123456"); err != nil {
		t.Fatalf("delivery through the test relay failed: %v", err)
	}
	select {
	case cap := <-captures:
		if len(cap.rcpt) != 1 || cap.rcpt[0] != "owner@example.com" {
			t.Errorf("expected recipient owner@example.com, got %v", cap.rcpt)
		}
		data := string(cap.data)
		for _, want := range []string{
			"From: kasir.mu <no-reply@kasir.mu>",
			"To: owner@example.com",
			"Subject: Your kasir.mu license recovery code",
			"recovery code is: 123456",
			"If you did NOT request this code",
		} {
			if !strings.Contains(data, want) {
				t.Errorf("recovery email missing %q:\n%s", want, data)
			}
		}
	default:
		t.Fatal("expected a captured recovery email, none arrived")
	}

	// A relay that rejects MAIL FROM (unverified sender) must surface.
	rejectAddr, _ := runSMTPServer(t, nil, true, testTLSCertPtr(t))
	_, rejectPort, _ := net.SplitHostPort(rejectAddr)
	t.Setenv("OZ_SMTP_PORT", rejectPort)
	t.Setenv("OZ_SMTP_FROM", "alerts@example.com")
	if err := sendLicenseRecoveryEmailSMTP("owner@example.com", "123456"); err == nil {
		t.Fatal("a relay refusal must propagate as an error, not a silent drop")
	}
	// Empty port defaults to 587: nothing listens there on the test
	// host, so the dial must fail rather than silently succeed.
	t.Setenv("OZ_SMTP_PORT", "")
	if err := sendLicenseRecoveryEmailSMTP("owner@example.com", "123456"); err == nil {
		t.Fatal("default-port delivery to a dead relay must error")
	}
}
