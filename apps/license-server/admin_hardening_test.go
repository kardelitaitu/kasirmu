package main

import (
	"net/http"
	"testing"
)

// Admin-key guessing must be rate limited per IP: after the failure
// budget is spent, further attempts are refused with 429 without even
// checking the credential — including a correct key from that IP until
// the window passes. Successful auth does not consume the budget.
func TestAdminAuth_FailureRateLimit(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "correct-admin-key-for-test-0123456789")

	// Successful calls do not consume the failure budget.
	for i := 0; i < adminAuthFailureMax+2; i++ {
		rec := webRequest(t, se, http.MethodGet, "/api/v1/admin/tenants", "",
			"", "Bearer correct-admin-key-for-test-0123456789")
		if rec.Code != http.StatusOK {
			t.Fatalf("valid admin key call %d: expected 200, got %d: %s", i+1, rec.Code, rec.Body.String())
		}
	}

	for i := 0; i < adminAuthFailureMax; i++ {
		rec := webRequest(t, se, http.MethodGet, "/api/v1/admin/tenants", "",
			"", "Bearer wrong-key-guess")
		if rec.Code != http.StatusUnauthorized {
			t.Fatalf("wrong key attempt %d: expected 401, got %d: %s", i+1, rec.Code, rec.Body.String())
		}
	}

	rec := webRequest(t, se, http.MethodGet, "/api/v1/admin/tenants", "",
		"", "Bearer wrong-key-guess")
	if rec.Code != http.StatusTooManyRequests {
		t.Errorf("attempt past failure budget: expected 429, got %d: %s", rec.Code, rec.Body.String())
	}
	// Even the correct key is not checked once the budget is spent, so
	// the endpoint stops being a guessing oracle for that IP.
	rec = webRequest(t, se, http.MethodGet, "/api/v1/admin/tenants", "",
		"", "Bearer correct-admin-key-for-test-0123456789")
	if rec.Code != http.StatusTooManyRequests {
		t.Errorf("correct key past failure budget: expected 429, got %d: %s", rec.Code, rec.Body.String())
	}
}

// In production the admin key must exist and be strong: at least 32
// characters with real variety. Outside production boot stays forgiving
// (local dev, tests) and the admin surface simply 401s without a key.
func TestVerifyAdminKeyConfig_ProductionStrength(t *testing.T) {
	t.Setenv("OZ_PRODUCTION", "1")
	for _, key := range []string{
		"",
		"secret-admin-key",
		"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		"abababababababababababababababababab",
	} {
		t.Setenv("OZ_ADMIN_KEY", key)
		if err := verifyAdminKeyConfig(); err == nil {
			t.Errorf("production admin key %q (len %d) must fail boot validation", key, len(key))
		}
	}
	for _, key := range []string{
		"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
		"Correct-Horse-Battery-Staple-42!x",
	} {
		t.Setenv("OZ_ADMIN_KEY", key)
		if err := verifyAdminKeyConfig(); err != nil {
			t.Errorf("production admin key len %d must pass boot validation: %v", len(key), err)
		}
	}

	t.Setenv("OZ_PRODUCTION", "")
	t.Setenv("OZ_ADMIN_KEY", "")
	if err := verifyAdminKeyConfig(); err != nil {
		t.Errorf("non-production without admin key must pass: %v", err)
	}
}
