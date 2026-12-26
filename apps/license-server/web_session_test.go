package main

import (
	"encoding/json"
	"net/http"
	"strings"
	"testing"
	"time"
)

// GET /api/v1/web/session is the BFF identity probe: it resolves the
// session WITHOUT sliding the TTL (a header probe on every page view must
// not keep a session alive), returns identity + expiry only, and never
// carries token material.
func TestWebSession_IdentityWithoutTouch(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "websession00001", "websession00001", "active")
	token := "websession-probe-token"
	webOtpStore.createSession(hashWebToken(token), "websession00001")

	// Pin a known sliding expiry; the probe must not move it.
	pinned := time.Now().Add(2 * time.Hour).UTC().Truncate(time.Second)
	webOtpStore.mu.Lock()
	webOtpStore.sessions[hashWebToken(token)].expiresAt = pinned
	absolute := webOtpStore.sessions[hashWebToken(token)].absoluteExpiresAt
	webOtpStore.mu.Unlock()

	rec := webRequest(t, se, http.MethodGet, "/api/v1/web/session", "",
		"http://localhost:4321", "Bearer "+token)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), token) || strings.Contains(rec.Body.String(), `"token"`) {
		t.Errorf("response must not carry token material: %s", rec.Body.String())
	}
	var resp struct {
		Email             string `json:"email"`
		TenantID          string `json:"tenant_id"`
		TenantIDCamel     string `json:"tenantId"`
		ExpiresAt         string `json:"expires_at"`
		AbsoluteExpiresAt string `json:"absolute_expires_at"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if resp.Email != "websession00001@example.com" {
		t.Errorf("email = %q", resp.Email)
	}
	if resp.TenantID != "websession00001" || resp.TenantIDCamel != "websession00001" {
		t.Errorf("tenant id fields = %q/%q", resp.TenantID, resp.TenantIDCamel)
	}
	if resp.ExpiresAt != pinned.Format(time.RFC3339) {
		t.Errorf("expires_at = %q, want pinned %q", resp.ExpiresAt, pinned.Format(time.RFC3339))
	}
	if resp.AbsoluteExpiresAt != absolute.UTC().Format(time.RFC3339) {
		t.Errorf("absolute_expires_at = %q, want %q", resp.AbsoluteExpiresAt, absolute.UTC().Format(time.RFC3339))
	}

	webOtpStore.mu.Lock()
	after := webOtpStore.sessions[hashWebToken(token)].expiresAt
	webOtpStore.mu.Unlock()
	if !after.Equal(pinned) {
		t.Errorf("probe touched sliding expiry: before %v after %v", pinned, after)
	}
}

func TestWebSession_RejectsMissingInvalidAndForeignOrigin(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "websession00002", "websession00002", "active")
	token := "websession-probe-token-2"
	webOtpStore.createSession(hashWebToken(token), "websession00002")

	if rec := webRequest(t, se, http.MethodGet, "/api/v1/web/session", "",
		"http://localhost:4321", ""); rec.Code != http.StatusUnauthorized {
		t.Errorf("no token: expected 401, got %d", rec.Code)
	}
	if rec := webRequest(t, se, http.MethodGet, "/api/v1/web/session", "",
		"http://localhost:4321", "Bearer not-a-session"); rec.Code != http.StatusUnauthorized {
		t.Errorf("invalid token: expected 401, got %d", rec.Code)
	}
	if rec := webRequest(t, se, http.MethodGet, "/api/v1/web/session", "",
		"https://evil.example.com", "Bearer "+token); rec.Code != http.StatusForbidden {
		t.Errorf("foreign origin: expected 403, got %d", rec.Code)
	}
	// Non-browser caller (Worker BFF, no Origin) with a valid token works:
	// the Worker enforces browser Origin/CSRF on its side.
	if rec := webRequest(t, se, http.MethodGet, "/api/v1/web/session", "",
		"", "Bearer "+token); rec.Code != http.StatusOK {
		t.Errorf("no-origin Worker probe: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
}
