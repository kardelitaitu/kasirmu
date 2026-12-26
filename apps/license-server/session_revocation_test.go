package main

import (
	"encoding/json"
	"net/http"
	"testing"
)

// Password change while signed in must revoke every OTHER web session for
// the tenant (a stolen token dies with the credential rotation) while the
// session performing the change — and other tenants' sessions — survive.
func TestSetPassword_RevokesOtherSessions(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenantWithPassword(t, app, "pwrevoke0000001", "pwrevoke0000001", "CurrentPw!123")
	seedTenantWithPassword(t, app, "pwrevoke0000002", "pwrevoke0000002", "CurrentPw!123")

	current := "pwrevoke-current-token"
	other := "pwrevoke-other-token"
	foreign := "pwrevoke-foreign-token"
	webOtpStore.createSession(hashWebToken(current), "pwrevoke0000001")
	webOtpStore.createSession(hashWebToken(other), "pwrevoke0000001")
	webOtpStore.createSession(hashWebToken(foreign), "pwrevoke0000002")

	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/set-password",
		`{"password":"RotatedPw!456"}`, "http://localhost:4321", "Bearer "+current)
	if rec.Code != http.StatusOK {
		t.Fatalf("set-password expected 200, got %d: %s", rec.Code, rec.Body.String())
	}

	if got := webOtpStore.getSession(hashWebToken(other)); got != "" {
		t.Errorf("other session for tenant must be revoked on password change, still bound to %q", got)
	}
	if got := webOtpStore.getSession(hashWebToken(current)); got != "pwrevoke0000001" {
		t.Errorf("current session must survive password change, got %q", got)
	}
	if got := webOtpStore.getSession(hashWebToken(foreign)); got != "pwrevoke0000002" {
		t.Errorf("another tenant's session must be untouched, got %q", got)
	}

	// The revoked token must also fail at the HTTP door, not just in-store.
	me := webRequest(t, se, http.MethodGet, "/api/v1/web/me", "",
		"http://localhost:4321", "Bearer "+other)
	if me.Code != http.StatusUnauthorized {
		t.Errorf("revoked session /me expected 401, got %d: %s", me.Code, me.Body.String())
	}
}

// Password reset proves inbox ownership, not possession of any existing
// session: every pre-existing session for the tenant must die, and only
// the freshly issued post-reset session works.
func TestResetPassword_RevokesPriorSessions(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "1")
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenantWithPassword(t, app, "pwresetrevoke01", "pwresetrevoke01", "OldPassw0rd!")
	seedTenantWithPassword(t, app, "pwresetrevoke02", "pwresetrevoke02", "OldPassw0rd!")

	prior := "pwreset-prior-token"
	prior2 := "pwreset-prior-token-2"
	foreign := "pwreset-foreign-token"
	webOtpStore.createSession(hashWebToken(prior), "pwresetrevoke01")
	webOtpStore.createSession(hashWebToken(prior2), "pwresetrevoke01")
	webOtpStore.createSession(hashWebToken(foreign), "pwresetrevoke02")

	webOtpStore.storeCode("pwresetrevoke01@example.com", hashOtpCode("123456"))
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/reset-password",
		`{"email":"pwresetrevoke01@example.com","code":"123456","password":"NewPassw0rd!2"}`,
		"http://localhost:4321", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("reset-password expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var resp struct {
		Token string `json:"token"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil || resp.Token == "" {
		t.Fatalf("expected a fresh session token in reset response: %v", err)
	}

	for _, tok := range []string{prior, prior2} {
		if got := webOtpStore.getSession(hashWebToken(tok)); got != "" {
			t.Errorf("prior session must be revoked on password reset, still bound to %q", got)
		}
	}
	if got := webOtpStore.getSession(hashWebToken(resp.Token)); got != "pwresetrevoke01" {
		t.Errorf("fresh post-reset session must work, got %q", got)
	}
	if got := webOtpStore.getSession(hashWebToken(foreign)); got != "pwresetrevoke02" {
		t.Errorf("another tenant's session must be untouched, got %q", got)
	}
}
