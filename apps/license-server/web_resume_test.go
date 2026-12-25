package main

// Tests for POST /api/v1/web/subscription/resume — the web-session
// counterpart of the API-key POST /api/v1/license/resume (resume.go).
// The tenant is derived from the session alone; the request body carries
// no tenant/subscription identifiers the handler may honor.

import (
	"encoding/json"
	"net/http"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

const webResumePath = "/api/v1/web/subscription/resume"

// seedWebResumeTenant seeds a tenant + one subscription in the given
// status and issues a web session token for the tenant. When pausedAt /
// pausedUntil are non-zero they are stored on the subscription.
func seedWebResumeTenant(t *testing.T, app *tests.TestApp, tenantID, status string, pausedAt, pausedUntil time.Time) string {
	t.Helper()
	seedTenant(t, app, tenantID, "webresumeapikey-"+tenantID, "active")
	if status != "" {
		seedSubscriptionForPause(t, app, tenantID, "plus", status)
		if !pausedAt.IsZero() || !pausedUntil.IsZero() {
			sub := webResumeSub(t, app, tenantID)
			if !pausedAt.IsZero() {
				sub.Set("paused_at", pausedAt)
			}
			if !pausedUntil.IsZero() {
				sub.Set("paused_until", pausedUntil)
			}
			if err := app.Save(sub); err != nil {
				t.Fatalf("set pause timestamps for %q: %v", tenantID, err)
			}
		}
	}
	token := "web-resume-token-" + tenantID
	webOtpStore.createSession(hashWebToken(token), tenantID)
	return token
}

func webResumeSub(t *testing.T, app *tests.TestApp, tenantID string) *core.Record {
	t.Helper()
	rec, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tid}", map[string]any{"tid": tenantID})
	if err != nil {
		t.Fatalf("find subscription for %q: %v", tenantID, err)
	}
	return rec
}

func decodeWebResumeBody(t *testing.T, body []byte) map[string]any {
	t.Helper()
	var resp map[string]any
	if err := json.Unmarshal(body, &resp); err != nil {
		t.Fatalf("parse response %q: %v", body, err)
	}
	return resp
}

// Early web resume credits the ACTUAL elapsed pause (10 days), not the
// planned pause window (~90 days), re-signs the payload, and clears the
// pause fields — identical semantics to the API-key endpoint (LSE-15).
func TestWebResume_ExtendsExpiryByActualPausedDurationAndResigns(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	now := time.Now().UTC()
	token := seedWebResumeTenant(t, app, "webresume000001", "paused",
		now.Add(-10*24*time.Hour), now.Add(80*24*time.Hour))
	originalExpiry := webResumeSub(t, app, "webresume000001").GetDateTime("expires_at").Time()
	originalSignature := webResumeSub(t, app, "webresume000001").GetString("signature")

	rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, `{}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	resp := decodeWebResumeBody(t, rec.Body.Bytes())
	if resp["status"] != "active" {
		t.Errorf("status = %v, want active", resp["status"])
	}
	if resp["resumed"] != true {
		t.Errorf("resumed = %v, want true", resp["resumed"])
	}
	if resp["tier_key"] != "plus" {
		t.Errorf("tier_key = %v, want plus", resp["tier_key"])
	}
	if v, present := resp["paused_until"]; !present || v != nil {
		t.Errorf("paused_until = %v (present=%v), want JSON null", v, present)
	}
	if secs, ok := resp["paused_duration_seconds"].(float64); !ok ||
		secs < float64(10*24*time.Hour/time.Second)-120 ||
		secs > float64(10*24*time.Hour/time.Second)+120 {
		t.Errorf("paused_duration_seconds = %v, want ~%d (actual elapsed, not planned)",
			resp["paused_duration_seconds"], int64(10*24*time.Hour/time.Second))
	}

	sub := webResumeSub(t, app, "webresume000001")
	if sub.GetString("status") != "active" {
		t.Errorf("DB status = %q, want active", sub.GetString("status"))
	}
	newExpiry := sub.GetDateTime("expires_at").Time()
	want := originalExpiry.Add(10 * 24 * time.Hour)
	if diff := newExpiry.Sub(want); diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("expires_at = %v, want %v (original + actual 10 paused days; diff %v)",
			newExpiry, want, diff)
	}
	if resp["expires_at"] != newExpiry.UTC().Format(time.RFC3339) {
		t.Errorf("response expires_at = %v, want %v", resp["expires_at"],
			newExpiry.UTC().Format(time.RFC3339))
	}
	wantGrace := calculateGraceUntil("plus", newExpiry)
	if diff := sub.GetDateTime("grace_until").Time().Sub(wantGrace); diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("grace_until = %v, want recomputed %v", sub.GetDateTime("grace_until").Time(), wantGrace)
	}
	if !sub.GetDateTime("paused_at").Time().IsZero() || !sub.GetDateTime("paused_until").Time().IsZero() {
		t.Error("paused_at/paused_until must be cleared after web resume")
	}
	if sub.GetString("signature") == originalSignature || sub.GetString("signature") == "" ||
		sub.GetString("signed_payload") == "" || sub.GetString("signed_payload") == "test-payload" {
		t.Error("payload must be re-signed on web resume")
	}
}

// Idempotency: a second call (and any call on an already-active
// subscription) is a 200 no-op returning current state — expiry must not
// be extended twice.
func TestWebResume_SecondCallIsNoOp(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	now := time.Now().UTC()
	token := seedWebResumeTenant(t, app, "webresume000002", "paused",
		now.Add(-5*24*time.Hour), now.Add(25*24*time.Hour))

	rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("first resume: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	expiryAfterFirst := webResumeSub(t, app, "webresume000002").GetDateTime("expires_at").Time()
	sigAfterFirst := webResumeSub(t, app, "webresume000002").GetString("signature")

	rec = doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("second resume: expected 200 no-op, got %d: %s", rec.Code, rec.Body.String())
	}
	resp := decodeWebResumeBody(t, rec.Body.Bytes())
	if resp["status"] != "active" || resp["resumed"] != false {
		t.Errorf("second resume resp = %v, want status=active resumed=false", resp)
	}
	if got := webResumeSub(t, app, "webresume000002").GetDateTime("expires_at").Time(); !got.Equal(expiryAfterFirst) {
		t.Errorf("expiry moved on no-op resume: %v -> %v", expiryAfterFirst, got)
	}
	if got := webResumeSub(t, app, "webresume000002").GetString("signature"); got != sigAfterFirst {
		t.Error("signature changed on no-op resume")
	}
}

// The tenant comes from the session only: naming another tenant (or its
// subscription) in the body must not resume that tenant's subscription.
func TestWebResume_OtherTenantUnreachableViaSession(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	now := time.Now().UTC()
	tokenA := seedWebResumeTenant(t, app, "webresume00000a", "paused",
		now.Add(-3*24*time.Hour), now.Add(27*24*time.Hour))
	seedWebResumeTenant(t, app, "webresume00000b", "paused",
		now.Add(-3*24*time.Hour), now.Add(27*24*time.Hour))
	expiryB := webResumeSub(t, app, "webresume00000b").GetDateTime("expires_at").Time()

	rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+tokenA,
		`{"tenant_id":"webresume00000b","tenantId":"webresume00000b"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 for session tenant, got %d: %s", rec.Code, rec.Body.String())
	}
	if got := webResumeSub(t, app, "webresume00000a").GetString("status"); got != "active" {
		t.Errorf("session tenant status = %q, want active", got)
	}
	subB := webResumeSub(t, app, "webresume00000b")
	if subB.GetString("status") != "paused" {
		t.Errorf("other tenant status = %q, want still paused", subB.GetString("status"))
	}
	if got := subB.GetDateTime("expires_at").Time(); !got.Equal(expiryB) {
		t.Errorf("other tenant expiry moved: %v -> %v", expiryB, got)
	}
}

// No subscription / revoked / expired (and other non-paused, non-active
// states) answer 409 with a stable machine-readable error code the
// website can localize, and leave the record untouched.
func TestWebResume_ConflictCodes(t *testing.T) {
	cases := []struct {
		name     string
		tenantID string
		status   string // "" = no subscription
		wantCode string
	}{
		{"no subscription", "webresumenone01", "", "no_subscription"},
		{"revoked", "webresumerev001", "revoked", "subscription_revoked"},
		{"expired", "webresumeexp001", "expired", "subscription_expired"},
		{"grace period", "webresumegrc001", "grace_period", "subscription_not_paused"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			token := seedWebResumeTenant(t, app, tc.tenantID, tc.status, time.Time{}, time.Time{})

			rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, "")
			if rec.Code != http.StatusConflict {
				t.Fatalf("expected 409, got %d: %s", rec.Code, rec.Body.String())
			}
			resp := decodeWebResumeBody(t, rec.Body.Bytes())
			if resp["error"] != tc.wantCode {
				t.Errorf("error = %v, want %q", resp["error"], tc.wantCode)
			}
			if tc.status != "" {
				if got := webResumeSub(t, app, tc.tenantID).GetString("status"); got != tc.status {
					t.Errorf("status mutated on conflict: %q -> %q", tc.status, got)
				}
			}
		})
	}
}

func TestWebResume_AuthRequired(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedWebResumeTenant(t, app, "webresumeauth01", "paused",
		time.Now().UTC().Add(-24*time.Hour), time.Now().UTC().Add(29*24*time.Hour))

	for _, auth := range []string{"", "Bearer not-a-real-session"} {
		rec := doJSON(mux, http.MethodPost, webResumePath, auth, "")
		if rec.Code != http.StatusUnauthorized {
			t.Errorf("auth %q: expected 401, got %d: %s", auth, rec.Code, rec.Body.String())
		}
	}
	if got := webResumeSub(t, app, "webresumeauth01").GetString("status"); got != "paused" {
		t.Errorf("unauthenticated call mutated subscription: status %q", got)
	}
}

// Rate limit: 5 calls/hour per tenant (mirroring the API-key resume
// budget); the 6th answers 429.
func TestWebResume_RateLimited(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	token := seedWebResumeTenant(t, app, "webresumerate01", "active", time.Time{}, time.Time{})

	for i := 1; i <= 5; i++ {
		rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, "")
		if rec.Code != http.StatusOK {
			t.Fatalf("call %d: expected 200, got %d: %s", i, rec.Code, rec.Body.String())
		}
	}
	rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, "")
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("6th call: expected 429, got %d: %s", rec.Code, rec.Body.String())
	}
}

// /me exposes the pause window only while paused: RFC3339 paused_until /
// paused_at (plus the camelCase pausedUntil / pausedAt aliases matching
// the rest of the /me subscription block), JSON null once resumed.
func TestMe_PausedUntilOnlyWhilePaused(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	pausedAt := time.Now().UTC().Add(-2 * 24 * time.Hour).Truncate(time.Second)
	pausedUntil := time.Now().UTC().Add(28 * 24 * time.Hour).Truncate(time.Second)
	token := seedWebResumeTenant(t, app, "webresumeme0001", "paused", pausedAt, pausedUntil)

	meSubscription := func() map[string]any {
		t.Helper()
		rec := doJSON(mux, http.MethodGet, "/api/v1/web/me", "Bearer "+token, "")
		if rec.Code != http.StatusOK {
			t.Fatalf("/me: expected 200, got %d: %s", rec.Code, rec.Body.String())
		}
		body := decodeWebResumeBody(t, rec.Body.Bytes())
		sub, ok := body["subscription"].(map[string]any)
		if !ok {
			t.Fatalf("/me subscription = %v, want object", body["subscription"])
		}
		return sub
	}

	sub := meSubscription()
	if sub["status"] != "paused" {
		t.Fatalf("/me status = %v, want paused", sub["status"])
	}
	for _, key := range []string{"paused_until", "pausedUntil"} {
		if sub[key] != pausedUntil.Format(time.RFC3339) {
			t.Errorf("/me %s = %v, want %q", key, sub[key], pausedUntil.Format(time.RFC3339))
		}
	}
	for _, key := range []string{"paused_at", "pausedAt"} {
		if sub[key] != pausedAt.Format(time.RFC3339) {
			t.Errorf("/me %s = %v, want %q", key, sub[key], pausedAt.Format(time.RFC3339))
		}
	}

	rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("resume: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}

	sub = meSubscription()
	if sub["status"] != "active" {
		t.Fatalf("/me status after resume = %v, want active", sub["status"])
	}
	for _, key := range []string{"paused_until", "pausedUntil", "paused_at", "pausedAt"} {
		if v, present := sub[key]; !present || v != nil {
			t.Errorf("/me %s after resume = %v (present=%v), want JSON null", key, v, present)
		}
	}
}
