package main

// /status latest-subscription lookup failure: when no ACTIVE
// subscription exists, handleStatus re-queries for the latest
// subscription to report its real lifecycle status (paused /
// grace_period / expired / revoked). That second query's error was
// swallowed (`lerr == nil && len(latest) > 0`), so a database
// failure fell through to the no-subscription defaults and answered
// 200 with status="active", tier="free" — an invented verdict a
// paused/revoked tenant's clients cache, the same fail-open shape
// the machine lookup and the active-subscription query already
// refuse with a 500. A query failure is not a lifecycle verdict:
// fail the request; only an empty result means Free tenant.

import (
	"encoding/json"
	"net/http"
	"strings"
	"testing"
)

func TestStatus_LatestSubscriptionLookupDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statuslatestf01"
	apiKey := "test-api-key-status-latest-failclosed"
	seedTenant(t, app, tenantID, apiKey, "active")
	// No active subscription: the latest (paused) row is the verdict.
	seedSubscription(t, app, tenantID, "pro", "paused")

	// Control: a healthy lookup reports the paused verdict.
	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, "")
	if err := handleStatus(app)(e); err != nil {
		t.Fatalf("healthy /status: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("healthy /status = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("unmarshal healthy /status: %v", err)
	}
	if resp["status"] != "paused" || resp["active"] != false {
		t.Fatalf("healthy /status status=%v active=%v, want paused/false", resp["status"], resp["active"])
	}

	// Database error on the SECOND subscriptions query (the latest-
	// subscription re-query; the first, active-only query succeeds
	// empty): fail closed instead of inventing active/free.
	faulty := &sliceMFaultApp{App: app, failQuery: "subscriptions", failQueryAt: 2}
	e, rec = sliceMEvent(faulty, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, "")
	if err := handleStatus(faulty)(e); err != nil {
		t.Fatalf("faulty /status returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty /status = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"status":"active"`) {
		t.Errorf("faulty /status invented an active verdict: %s", rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "subscription lookup failed") {
		t.Errorf("faulty /status body = %s, want subscription lookup failure", rec.Body.String())
	}
}
