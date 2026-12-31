package main

// Pause/resume persistence-failure pins, twin of the renew
// key-consumption fix: when the subscription Save fails, neither
// door may report success or hand out a signed payload for a state
// change that never landed. Pause reporting "paused" while the row
// stays active would let the paid period keep burning under a
// frozen-period promise; resume returning a re-signed, extended
// payload while the row stays paused would grant the extension
// twice once a healthy resume later credits the same pause again.
// Both already fail closed (500, row untouched) — these pins keep
// it that way, with a healthy control proving the retry still works.

import (
	"net/http"
	"strings"
	"testing"
	"time"
)

func TestPause_SaveDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "pausefail000001"
	apiKey := "pausefailkey001"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "active")

	faulty := &sliceMFaultApp{App: app, failSave: "subscriptions"}
	e, rec := sliceMEvent(faulty, http.MethodPost, "/api/v1/license/pause",
		"Bearer "+apiKey, `{"pause_months":1}`)
	if err := handlePause(faulty)(e); err != nil {
		t.Fatalf("faulty /pause returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty /pause = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	sub, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tenant_id}", map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscription: %v", err)
	}
	if sub.GetString("status") != "active" {
		t.Fatalf("after faulty /pause status = %q, want active (pause never landed)",
			sub.GetString("status"))
	}
	if !sub.GetDateTime("paused_until").IsZero() {
		t.Errorf("after faulty /pause paused_until = %v, want unset",
			sub.GetDateTime("paused_until").Time())
	}

	// Healthy retry still pauses.
	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/pause",
		"Bearer "+apiKey, `{"pause_months":1}`)
	if err := handlePause(app)(e); err != nil {
		t.Fatalf("healthy /pause: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("healthy /pause = %d, want 200: %s", rec.Code, rec.Body.String())
	}
}

func TestResume_SaveDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "resumefail00001"
	apiKey := "resumefailkey01"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "paused")

	now := time.Now().UTC()
	sub, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tenant_id}", map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscription: %v", err)
	}
	origExpiry := sub.GetDateTime("expires_at").Time()
	sub.Set("paused_at", now.Add(-10*24*time.Hour))
	sub.Set("paused_until", now.Add(20*24*time.Hour))
	if err := app.Save(sub); err != nil {
		t.Fatalf("set pause window: %v", err)
	}

	faulty := &sliceMFaultApp{App: app, failSave: "subscriptions"}
	e, rec := sliceMEvent(faulty, http.MethodPost, "/api/v1/license/resume",
		"Bearer "+apiKey, `{}`)
	if err := handleResume(faulty)(e); err != nil {
		t.Fatalf("faulty /resume returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty /resume = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("faulty /resume granted a signed extension: %s", rec.Body.String())
	}
	after, err := app.FindFirstRecordByFilter("subscriptions",
		"tenant_id = {:tenant_id}", map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscription after faulty /resume: %v", err)
	}
	if after.GetString("status") != "paused" {
		t.Fatalf("after faulty /resume status = %q, want paused (resume never landed)",
			after.GetString("status"))
	}
	if got := after.GetDateTime("expires_at").Time(); !got.Equal(origExpiry) {
		t.Errorf("after faulty /resume expires_at = %v, want unchanged %v", got, origExpiry)
	}

	// Healthy retry still resumes and extends exactly once.
	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/resume",
		"Bearer "+apiKey, `{}`)
	if err := handleResume(app)(e); err != nil {
		t.Fatalf("healthy /resume: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("healthy /resume = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("healthy /resume missing signed_payload: %s", rec.Body.String())
	}
}
