package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// seedSubscriptionForPause creates a subscription record for pause/resume tests.
func seedSubscriptionForPause(t *testing.T, app *tests.TestApp, tenantID, tierKey, status string) {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatalf("subscriptions collection not found: %v", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("tenant_id", []string{tenantID})
	rec.Set("tier_key", tierKey)
	rec.Set("status", status)
	rec.Set("starts_at", "2026-01-01T00:00:00Z")
	rec.Set("expires_at", futureTestExpiryRFC3339())
	rec.Set("signed_payload", "test-payload")
	rec.Set("signature", "test-sig")
	if err := app.Save(rec); err != nil {
		t.Fatalf("failed to seed subscription: %v", err)
	}
}

// ── Pause subscription tests ───────────────────────────────────────

func TestPauseSubscription(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pausetenant0001" // 15 chars
	apiKey := "oz_pausetestkey01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	// Pause for 1 month
	body := servePost(t, se, "/api/v1/license/pause", "Bearer "+apiKey, nil,
		`{"pause_months":1}`)
	if body.Code != 200 {
		t.Fatalf("expected 200 for pause, got %d: %s", body.Code, body.Body.String())
	}

	var resp map[string]any
	if err := json.Unmarshal(body.Body.Bytes(), &resp); err != nil {
		t.Fatalf("failed to parse response: %v", err)
	}
	if resp["status"] != "paused" {
		t.Errorf("expected status 'paused', got %v", resp["status"])
	}
	if resp["tier_key"] != "plus" {
		t.Errorf("expected tier_key 'plus', got %v", resp["tier_key"])
	}

	// Verify subscription is now paused in DB
	sub, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tenant_id} && status = 'paused'",
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("subscription not paused in DB: %v", err)
	}

	// Verify paused_until is ~1 month from now
	pausedUntil := sub.GetDateTime("paused_until").Time()
	expected := time.Now().UTC().AddDate(0, 1, 0)
	diff := pausedUntil.Sub(expected)
	if diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("paused_until should be ~1 month from now, got %v (diff %v)", pausedUntil, diff)
	}

	// Verify paused_at is set
	pausedAt := sub.GetDateTime("paused_at")
	if pausedAt.IsZero() {
		t.Error("paused_at should be set")
	}

	t.Logf("pause: subscription paused for 1 month until %s", pausedUntil.Format(time.RFC3339))
}

func TestPauseSubscription_InvalidMonths(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pauseinvalid001" // 15 chars
	apiKey := "oz_pauseinvalid01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	// Try pause with invalid months (0)
	body := servePost(t, se, "/api/v1/license/pause", "Bearer "+apiKey, nil,
		`{"pause_months":0}`)
	if body.Code != 400 {
		t.Fatalf("expected 400 for pause_months=0, got %d: %s", body.Code, body.Body.String())
	}

	// Try pause with invalid months (4)
	body = servePost(t, se, "/api/v1/license/pause", "Bearer "+apiKey, nil,
		`{"pause_months":4}`)
	if body.Code != 400 {
		t.Fatalf("expected 400 for pause_months=4, got %d: %s", body.Code, body.Body.String())
	}
}

func TestPauseSubscription_NoActiveSubscription(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pausenosub00001" // 15 chars
	apiKey := "oz_pausenosub01"
	seedTenant(t, app, tenantID, apiKey, "active")
	// No subscription seeded

	// Try to pause without an active subscription
	body := servePost(t, se, "/api/v1/license/pause", "Bearer "+apiKey, nil,
		`{"pause_months":1}`)
	if body.Code != 404 {
		t.Fatalf("expected 404 for no active subscription, got %d: %s", body.Code, body.Body.String())
	}
}

func TestPauseSubscription_MaxMonths(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pausemaxm000001" // 15 chars
	apiKey := "oz_pausemaxm01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	// Pause for 3 months (max allowed)
	body := servePost(t, se, "/api/v1/license/pause", "Bearer "+apiKey, nil,
		`{"pause_months":3}`)
	if body.Code != 200 {
		t.Fatalf("expected 200 for pause_months=3, got %d: %s", body.Code, body.Body.String())
	}

	// Verify paused_until is ~3 months from now
	sub, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tenant_id} && status = 'paused'",
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("subscription not paused in DB: %v", err)
	}
	pausedUntil := sub.GetDateTime("paused_until").Time()
	expected := time.Now().UTC().AddDate(0, 3, 0)
	diff := pausedUntil.Sub(expected)
	if diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("paused_until should be ~3 months from now, got %v (diff %v)", pausedUntil, diff)
	}
}

// ── Resume subscription tests ──────────────────────────────────────

func TestResumeSubscription(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "resumetenant001" // 15 chars
	apiKey := "oz_resumetest01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "paused")

	// Resume
	body := servePost(t, se, "/api/v1/license/resume", "Bearer "+apiKey, nil, "")
	if body.Code != 200 {
		t.Fatalf("expected 200 for resume, got %d: %s", body.Code, body.Body.String())
	}

	var resp map[string]any
	if err := json.Unmarshal(body.Body.Bytes(), &resp); err != nil {
		t.Fatalf("failed to parse response: %v", err)
	}
	if resp["status"] != "active" {
		t.Errorf("expected status 'active', got %v", resp["status"])
	}
	if resp["tier_key"] != "plus" {
		t.Errorf("expected tier_key 'plus', got %v", resp["tier_key"])
	}

	// Verify active in DB
	sub, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tenant_id} && status = 'active'",
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("subscription not active in DB: %v", err)
	}

	// Verify paused_at and paused_until are cleared
	pausedAt := sub.GetDateTime("paused_at")
	if !pausedAt.IsZero() {
		t.Errorf("paused_at should be zero after resume, got %v", pausedAt)
	}
	pausedUntil := sub.GetDateTime("paused_until")
	if !pausedUntil.IsZero() {
		t.Errorf("paused_until should be zero after resume, got %v", pausedUntil)
	}

	t.Log("resume: subscription resumed successfully")
}

func TestResumeSubscription_NotPaused(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "resumenotp00001" // 15 chars
	apiKey := "oz_resumenotp01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	// Try to resume an active subscription
	body := servePost(t, se, "/api/v1/license/resume", "Bearer "+apiKey, nil, "")
	if body.Code != 404 {
		t.Fatalf("expected 404 for no paused subscription, got %d: %s", body.Code, body.Body.String())
	}
}

func TestResumeSubscription_AuthRequired(t *testing.T) {
	resetRateLimiters()
	_, se := setupDirectApp(t)

	// Try resume without auth
	body := servePost(t, se, "/api/v1/license/resume", "", nil, "")
	if body.Code != 401 {
		t.Fatalf("expected 401 for missing auth, got %d: %s", body.Code, body.Body.String())
	}
}

func TestPauseSubscription_AuthRequired(t *testing.T) {
	resetRateLimiters()
	_, se := setupDirectApp(t)

	// Try pause without auth
	body := servePost(t, se, "/api/v1/license/pause", "", nil, `{"pause_months":1}`)
	if body.Code != 401 {
		t.Fatalf("expected 401 for missing auth, got %d: %s", body.Code, body.Body.String())
	}
}

// ── LSE-16: pause/resume share the per-IP bucket ───────────────────
// They were the only findTenantByAPIKey (bcrypt) endpoints without the
// persisted IP budget — an unauthenticated client could hammer them for
// cheap CPU exhaustion. The limiter fires after body validation (pause)
// / before auth (resume), so a well-formed request from an exhausted IP
// answers 429 instead of reaching bcrypt.

func TestPauseResume_RateLimited(t *testing.T) {
	resetRateLimiters()
	_, se := setupDirectApp(t)

	testIP := "10.99.99.93"
	for i := 0; i < ipRateLimiter.maxPerHr; i++ {
		ipRateLimiter.allow(testIP)
	}

	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	// Pause: well-formed body + garbage bearer → 429 (limiter precedes
	// the bcrypt lookup).
	req := httptest.NewRequest("POST", "/api/v1/license/pause",
		strings.NewReader(`{"pause_months":2}`))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer oz_notarealkey0000")
	req.RemoteAddr = testIP + ":1234"
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("pause: expected 429 once the IP budget is exhausted, got %d: %s", rec.Code, rec.Body.String())
	}

	// Resume: same exhausted IP → 429.
	req2 := httptest.NewRequest("POST", "/api/v1/license/resume", nil)
	req2.Header.Set("Authorization", "Bearer oz_notarealkey0000")
	req2.RemoteAddr = testIP + ":1234"
	rec2 := httptest.NewRecorder()
	mux.ServeHTTP(rec2, req2)
	if rec2.Code != http.StatusTooManyRequests {
		t.Fatalf("resume: expected 429 once the IP budget is exhausted, got %d: %s", rec2.Code, rec2.Body.String())
	}
}

// ── LSE-15: pausing must freeze the paid period, not consume it ──────

// TestResumeSubscription_ExtendsExpiryByPausedDuration pins the LSE-15
// fix: an early manual resume extends expires_at by the ACTUAL paused
// duration and re-signs the payload (the old code only flipped the
// status — the customer silently lost the paused months despite the doc
// comment claiming "resets the billing cycle").
func TestResumeSubscription_ExtendsExpiryByPausedDuration(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "lse15tenant0001" // 15 chars
	apiKey := "oz_lse15resume01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "paused")

	// Simulate a pause that started 10 days ago out of a 3-month window.
	sub, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tid}", map[string]any{"tid": tenantID})
	if err != nil {
		t.Fatalf("find seeded sub: %v", err)
	}
	sub.Set("paused_at", time.Now().UTC().Add(-10*24*time.Hour))
	sub.Set("paused_until", time.Now().UTC().AddDate(0, 3, 0))
	if err := app.Save(sub); err != nil {
		t.Fatalf("set pause timestamps: %v", err)
	}
	originalExpiry := sub.GetDateTime("expires_at").Time()
	originalSignature := sub.GetString("signature")

	body := servePost(t, se, "/api/v1/license/resume", "Bearer "+apiKey, nil, "")
	if body.Code != 200 {
		t.Fatalf("expected 200 for resume, got %d: %s", body.Code, body.Body.String())
	}

	resumed, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tid} && status = 'active'", map[string]any{"tid": tenantID})
	if err != nil {
		t.Fatalf("subscription not active after resume: %v", err)
	}

	newExpiry := resumed.GetDateTime("expires_at").Time()
	want := originalExpiry.Add(10 * 24 * time.Hour)
	diff := newExpiry.Sub(want)
	if diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("expires_at should be extended by exactly the 10 paused days: got %v, want %v (diff %v)",
			newExpiry, want, diff)
	}

	// grace_until must be recomputed from the new expiry.
	wantGrace := calculateGraceUntil("plus", newExpiry)
	graceDiff := resumed.GetDateTime("grace_until").Time().Sub(wantGrace)
	if graceDiff < -2*time.Minute || graceDiff > 2*time.Minute {
		t.Errorf("grace_until not recomputed: got %v, want %v",
			resumed.GetDateTime("grace_until").Time(), wantGrace)
	}

	// The payload must have been RE-SIGNED, not left as the seeded stub.
	if resumed.GetString("signature") == originalSignature {
		t.Error("signature was not renewed on resume — payload still stale")
	}
	if resumed.GetString("signature") == "" || resumed.GetString("signed_payload") == "" {
		t.Error("signed_payload/signature must be set after resume")
	}

	// The response carries the fresh signed payload for the device.
	var resp map[string]any
	if err := json.Unmarshal(body.Body.Bytes(), &resp); err != nil {
		t.Fatalf("parse response: %v", err)
	}
	if resp["signed_payload"] == nil || resp["signature"] == nil {
		t.Error("resume response must include signed_payload and signature (device offline sync)")
	}
}

// TestAutoResumeScanner_ResumesPastPauseWindow pins the scanner side of
// LSE-15: a subscription whose paused_until passed with no resume call is
// resumed by the scanner with the PLANNED pause length credited (not the
// extra time the record sat unresumed).
func TestAutoResumeScanner_ResumesPastPauseWindow(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "lse15scantest01" // 15 chars
	apiKey := "oz_lse15scan001"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "pro", "paused")

	sub, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tid}", map[string]any{"tid": tenantID})
	if err != nil {
		t.Fatalf("find seeded sub: %v", err)
	}
	// Pause started 100 days ago, planned for 90 days → ended 10 days ago.
	sub.Set("paused_at", time.Now().UTC().Add(-100*24*time.Hour))
	sub.Set("paused_until", time.Now().UTC().Add(-10*24*time.Hour))
	if err := app.Save(sub); err != nil {
		t.Fatalf("set pause timestamps: %v", err)
	}
	originalExpiry := sub.GetDateTime("expires_at").Time()

	runAutoResumeScanner(app)

	resumed, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tid} && status = 'active'", map[string]any{"tid": tenantID})
	if err != nil {
		t.Fatalf("scanner did not resume the subscription: %v", err)
	}

	// Extension = planned pause (90 days), NOT the elapsed 100 days.
	want := originalExpiry.Add(90 * 24 * time.Hour)
	diff := resumed.GetDateTime("expires_at").Time().Sub(want)
	if diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("expires_at should be extended by the planned 90 pause days: got %v, want %v (diff %v)",
			resumed.GetDateTime("expires_at").Time(), want, diff)
	}
	if !resumed.GetDateTime("paused_until").IsZero() {
		t.Error("paused_until should be cleared after auto-resume")
	}
	_ = se
}

// ── Bug: non-active tenant must not pause ───────────────────────────
// Resume (both arms) refuses a suspended/revoked tenant, but pause did
// not check tenant status at all: a frozen tenant could pause an active
// subscription, freezing the paid period and banking expiry credit that
// a later resume (once reactivated) would pay out. Mirror resume: the
// API-key arm answers the same uniform 401 as an unknown key.
func TestPauseSubscription_RefusesNonActiveTenant(t *testing.T) {
	for _, tc := range []struct{ tenantID, tenantStatus string }{
		{"pausesusp000001", "suspended"},
		{"pauserevok00001", "revoked"},
	} {
		resetRateLimiters()
		app, se := setupDirectApp(t)
		seedTenant(t, app, tc.tenantID, "pause-nonactive-key-"+tc.tenantID, tc.tenantStatus)
		seedSubscriptionForPause(t, app, tc.tenantID, "plus", "active")

		rec := servePost(t, se, "/api/v1/license/pause",
			"Bearer pause-nonactive-key-"+tc.tenantID, nil, `{"pause_months":1}`)
		if rec.Code != http.StatusUnauthorized {
			t.Fatalf("%s tenant pause: got %d, want 401: %s", tc.tenantStatus, rec.Code, rec.Body.String())
		}
		sub := webResumeSub(t, app, tc.tenantID)
		if sub.GetString("status") != "active" {
			t.Errorf("%s tenant: subscription status = %q, want still active", tc.tenantStatus, sub.GetString("status"))
		}
		if !sub.GetDateTime("paused_at").IsZero() || !sub.GetDateTime("paused_until").IsZero() {
			t.Errorf("%s tenant: pause fields set by refused pause: paused_at=%v paused_until=%v",
				tc.tenantStatus, sub.GetDateTime("paused_at"), sub.GetDateTime("paused_until"))
		}
		app.Cleanup()
	}

	// Active control still pauses.
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "pauseactive0001", "pause-active-key-0001", "active")
	seedSubscriptionForPause(t, app, "pauseactive0001", "plus", "active")
	rec := servePost(t, se, "/api/v1/license/pause", "Bearer pause-active-key-0001", nil, `{"pause_months":1}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("active tenant pause: got %d, want 200: %s", rec.Code, rec.Body.String())
	}
	if got := webResumeSub(t, app, "pauseactive0001").GetString("status"); got != "paused" {
		t.Errorf("active tenant: subscription status = %q, want paused", got)
	}
}

// ── Stale-snapshot pause clobber ────────────────────────────────────
//
// handlePause fetched the active subscription with no tenant lock
// (unlike handleResume and the web pause), and pauseSubscription
// saved the whole in-memory record. A renewal / web-pause / revoke
// landing between fetch and save was overwritten by the stale
// snapshot: renewed expires_at and signed payload rewound, an
// existing pause window moved, or a revoked subscription resurrected
// to paused (from where resume would reactivate it). The pause core
// must re-read the row and refuse unless it is still active, and
// must pause the fresh row so a renewal that landed meanwhile is
// preserved.

func TestPauseSubscription_RefusesStaleSnapshotAfterRenewAndPause(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pausestale00001" // 15 chars
	seedTenant(t, app, tenantID, "pause-stale-key-0001", "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	// The snapshot handlePause fetched before the concurrent writes.
	stale := webResumeSub(t, app, tenantID)

	// Meanwhile the tenant renews (paid period extended a year, fresh
	// signed payload) and pauses via the web portal.
	now := time.Now().UTC()
	current := webResumeSub(t, app, tenantID)
	renewedExpiry := current.GetDateTime("expires_at").Time().AddDate(1, 0, 0)
	pausedUntil := now.AddDate(0, 1, 0)
	current.Set("expires_at", renewedExpiry)
	current.Set("signed_payload", "renewed-payload")
	current.Set("status", "paused")
	current.Set("paused_at", now)
	current.Set("paused_until", pausedUntil)
	if err := app.Save(current); err != nil {
		t.Fatalf("renew + web pause: %v", err)
	}

	// The stale snapshot must now be refused, not applied.
	if _, err := pauseSubscription(app, stale, 3, now.Add(time.Hour)); err == nil {
		t.Fatal("stale snapshot pause must be refused, got nil error")
	}

	after := webResumeSub(t, app, tenantID)
	if got := after.GetString("status"); got != "paused" {
		t.Errorf("existing pause must survive stale pause: status = %q, want paused", got)
	}
	if got := after.GetDateTime("expires_at").Time(); !got.Equal(renewedExpiry) {
		t.Errorf("renewed expiry must not be rewound: got %v, want %v", got, renewedExpiry)
	}
	if got := after.GetString("signed_payload"); got != "renewed-payload" {
		t.Errorf("renewed signed payload must not be rewound: got %q", got)
	}
	if got := after.GetDateTime("paused_until").Time(); got.Sub(pausedUntil) > 2*time.Second || pausedUntil.Sub(got) > 2*time.Second {
		t.Errorf("existing pause window must not move: got %v, want %v", got, pausedUntil)
	}
}

func TestPauseSubscription_StaleSnapshotPreservesRenewalWhenStillActive(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pausestale00002" // 15 chars
	seedTenant(t, app, tenantID, "pause-stale-key-0002", "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	stale := webResumeSub(t, app, tenantID)

	// A renewal lands after the snapshot; the subscription is still
	// active, so pausing remains legitimate — but it must pause the
	// fresh row, not rewind the renewal.
	current := webResumeSub(t, app, tenantID)
	renewedExpiry := current.GetDateTime("expires_at").Time().AddDate(1, 0, 0)
	current.Set("expires_at", renewedExpiry)
	current.Set("signed_payload", "renewed-payload")
	if err := app.Save(current); err != nil {
		t.Fatalf("renew: %v", err)
	}

	now := time.Now().UTC()
	if _, err := pauseSubscription(app, stale, 1, now); err != nil {
		t.Fatalf("pause of still-active subscription must succeed: %v", err)
	}

	after := webResumeSub(t, app, tenantID)
	if got := after.GetString("status"); got != "paused" {
		t.Errorf("status = %q, want paused", got)
	}
	if got := after.GetDateTime("expires_at").Time(); !got.Equal(renewedExpiry) {
		t.Errorf("renewed expiry must be preserved: got %v, want %v", got, renewedExpiry)
	}
	if got := after.GetString("signed_payload"); got != "renewed-payload" {
		t.Errorf("renewed signed payload must be preserved: got %q", got)
	}
}

// An active-status subscription whose paid period already ended (the
// expired_active state: nothing flips status at expires_at) must not be
// pausable. Pause freezes the paid period and resume credits the elapsed
// pause to expires_at, so pausing after expiry and resuming months later
// would resurrect an unpaid term — repeatably, once per cycle.
func TestPauseSubscription_RefusesExpiredActiveSubscription(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pauseexpired001" // 15 chars
	apiKey := "pause-expired-key-01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	sub := webResumeSub(t, app, tenantID)
	expiredAt := time.Now().UTC().Add(-24 * time.Hour).Truncate(time.Millisecond)
	sub.Set("expires_at", expiredAt)
	if err := app.Save(sub); err != nil {
		t.Fatalf("expire subscription: %v", err)
	}

	body := servePost(t, se, "/api/v1/license/pause", "Bearer "+apiKey, nil,
		`{"pause_months":3}`)
	if body.Code != http.StatusConflict {
		t.Fatalf("pause of expired subscription: got %d, want 409: %s", body.Code, body.Body.String())
	}

	after := webResumeSub(t, app, tenantID)
	if got := after.GetString("status"); got != "active" {
		t.Errorf("refused pause must not change status: got %q, want active", got)
	}
	if !after.GetDateTime("paused_at").IsZero() {
		t.Error("refused pause must not stamp paused_at")
	}
	if got := after.GetDateTime("expires_at").Time(); !got.Equal(expiredAt) {
		t.Errorf("refused pause must not move expires_at: got %v, want %v", got, expiredAt)
	}
}

// Defence in depth for rows paused after expiry before the pause-side
// refusal existed: resume must not credit that pause to expires_at,
// because none of the elapsed pause was paid time.
func TestResumeSubscription_NoCreditWhenPauseStartedAfterExpiry(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "resumeexpired01" // 15 chars
	seedTenant(t, app, tenantID, "resume-expired-key-1", "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "paused")

	now := time.Now().UTC()
	expiredAt := now.AddDate(0, 0, -40).Truncate(time.Millisecond)
	sub := webResumeSub(t, app, tenantID)
	sub.Set("expires_at", expiredAt)
	sub.Set("paused_at", now.AddDate(0, 0, -30)) // pause began 10d after expiry
	sub.Set("paused_until", now.AddDate(0, 2, 0))
	if err := app.Save(sub); err != nil {
		t.Fatalf("seed paused-after-expiry subscription: %v", err)
	}
	sub = webResumeSub(t, app, tenantID)

	_, _, newExpiry, ext, err := resumeSubscription(app, sub, now)
	if err != nil {
		t.Fatalf("resumeSubscription: %v", err)
	}
	if ext != 0 {
		t.Errorf("extension = %v, want 0 for a pause that started after expiry", ext)
	}
	if !newExpiry.Equal(expiredAt) {
		t.Errorf("expires_at = %v, want unchanged %v", newExpiry, expiredAt)
	}
}
