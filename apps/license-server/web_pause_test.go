package main

import (
	"net/http"
	"testing"
	"time"
)

const webPausePath = "/api/v1/web/subscription/pause"

func TestWebPause_PausesActiveSessionTenantIgnoringBodyTenant(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	now := time.Now().UTC()
	token := seedWebResumeTenant(t, app, "webpause0000001", "active", time.Time{}, time.Time{})
	seedWebResumeTenant(t, app, "webpause0000002", "active", time.Time{}, time.Time{})

	rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, `{"pause_months":2,"tenant_id":"webpause0000002"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	resp := decodeWebResumeBody(t, rec.Body.Bytes())
	if resp["status"] != "paused" || resp["paused"] != true || resp["tier_key"] != "plus" {
		t.Errorf("resp = %v", resp)
	}
	sub := webResumeSub(t, app, "webpause0000001")
	if sub.GetString("status") != "paused" {
		t.Errorf("DB status = %q", sub.GetString("status"))
	}
	wantUntil := now.AddDate(0, 2, 0)
	if d := sub.GetDateTime("paused_until").Time().Sub(wantUntil); d < -2*time.Minute || d > 2*time.Minute {
		t.Errorf("paused_until diff %v", d)
	}
	if other := webResumeSub(t, app, "webpause0000002"); other.GetString("status") != "active" {
		t.Errorf("body tenant was honored: other status %q", other.GetString("status"))
	}
}

func TestWebPause_AlreadyPausedNoOpNeverExtends(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	now := time.Now().UTC()
	pausedAt, pausedUntil := now.Add(-24*time.Hour), now.AddDate(0, 1, 0)
	token := seedWebResumeTenant(t, app, "webpause0000003", "paused", pausedAt, pausedUntil)
	rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, `{"pause_months":3}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	resp := decodeWebResumeBody(t, rec.Body.Bytes())
	if resp["paused"] != false || resp["status"] != "paused" {
		t.Errorf("resp = %v, want paused:false no-op", resp)
	}
	sub := webResumeSub(t, app, "webpause0000003")
	if d := sub.GetDateTime("paused_until").Time().Sub(pausedUntil); d > time.Second || d < -time.Second {
		t.Errorf("paused_until moved by %v", d)
	}
}

func TestWebPause_InvalidMonths400Code(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	token := seedWebResumeTenant(t, app, "webpause0000004", "active", time.Time{}, time.Time{})
	for _, body := range []string{`{"pause_months":0}`, `{"pause_months":4}`, `{}`, `not-json`} {
		rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, body)
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("body %s: expected 400, got %d: %s", body, rec.Code, rec.Body.String())
		}
		if resp := decodeWebResumeBody(t, rec.Body.Bytes()); resp["error"] != "invalid_pause_months" {
			t.Errorf("body %s: error = %v", body, resp["error"])
		}
	}
}

func TestWebPause_ConflictVocabulary(t *testing.T) {
	cases := []struct{ status, code string }{
		{"", "no_subscription"},
		{"revoked", "subscription_revoked"},
		{"expired", "subscription_expired"},
		{"grace_period", "subscription_not_active"},
	}
	for i, c := range cases {
		app, mux := dashboardMux(t)
		id := "webpause000001" + string(rune('0'+i))
		token := seedWebResumeTenant(t, app, id, c.status, time.Time{}, time.Time{})
		rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, `{"pause_months":1}`)
		if rec.Code != http.StatusConflict {
			t.Errorf("%s: expected 409, got %d: %s", c.status, rec.Code, rec.Body.String())
		} else if resp := decodeWebResumeBody(t, rec.Body.Bytes()); resp["error"] != c.code {
			t.Errorf("%s: error = %v, want %s", c.status, resp["error"], c.code)
		}
		app.Cleanup()
	}
}

func TestWebPause_RateLimitAndUnauthenticated(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	token := seedWebResumeTenant(t, app, "webpause0000020", "active", time.Time{}, time.Time{})
	if rec := doJSON(mux, http.MethodPost, webPausePath, "", `{"pause_months":1}`); rec.Code != http.StatusUnauthorized && rec.Code != http.StatusForbidden {
		t.Errorf("unauthenticated: got %d: %s", rec.Code, rec.Body.String())
	}
	for i := 0; i < 5; i++ {
		rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, `{"pause_months":1}`)
		if rec.Code != http.StatusOK {
			t.Fatalf("call %d: got %d: %s", i+1, rec.Code, rec.Body.String())
		}
	}
	if rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, `{"pause_months":1}`); rec.Code != http.StatusTooManyRequests {
		t.Errorf("6th call: expected 429, got %d: %s", rec.Code, rec.Body.String())
	}
}

// Web arm of the same bug: web resume refuses a non-active tenant with
// 403 before the limiter; web pause checked only the subscription, so a
// suspended tenant with a live session could freeze the paid period.
func TestWebPause_RefusesNonActiveTenant(t *testing.T) {
	for _, tc := range []struct{ tenantID, tenantStatus string }{
		{"webpausesusp001", "suspended"},
		{"webpauserev0001", "revoked"},
	} {
		app, mux := dashboardMux(t)
		seedTenant(t, app, tc.tenantID, "webpause-nonactive-"+tc.tenantID, tc.tenantStatus)
		seedSubscriptionForPause(t, app, tc.tenantID, "plus", "active")
		token := "webpause-nonactive-token-" + tc.tenantID
		webOtpStore.createSession(hashWebToken(token), tc.tenantID)

		rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, `{"pause_months":1}`)
		if rec.Code != http.StatusForbidden {
			t.Fatalf("%s tenant web pause: got %d, want 403: %s", tc.tenantStatus, rec.Code, rec.Body.String())
		}
		if resp := decodeWebResumeBody(t, rec.Body.Bytes()); resp["error"] != "tenant account is suspended or revoked" {
			t.Errorf("%s tenant: error = %v, want web-resume refusal shape", tc.tenantStatus, resp["error"])
		}
		sub := webResumeSub(t, app, tc.tenantID)
		if sub.GetString("status") != "active" {
			t.Errorf("%s tenant: subscription status = %q, want still active", tc.tenantStatus, sub.GetString("status"))
		}
		if !sub.GetDateTime("paused_at").IsZero() || !sub.GetDateTime("paused_until").IsZero() {
			t.Errorf("%s tenant: pause fields set by refused pause", tc.tenantStatus)
		}
		app.Cleanup()
	}
}
