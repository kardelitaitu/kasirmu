package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// The enterprise_self_serve vertical mints a 30-day Enterprise trial
// (unlimited stores/POS) and exists for the approval-code flow, whose
// minted key carries tier_key=enterprise (enterprise_trial.go). A
// segmented trial key of any other tier must not be able to
// self-declare that vertical and upgrade itself: the vertical is a
// client-chosen string, so without binding it to the key record a
// 14-day Plus trial key becomes a 30-day Enterprise licence.
func TestActivateEnterpriseVerticalRequiresEnterpriseTrialKey(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	activate := func(key, email, machineID string) *httptest.ResponseRecorder {
		t.Helper()
		resetLimiterBuckets()
		body := strings.NewReader(`{"key":"` + key + `","email":"` + email +
			`","machine_id":"` + machineID + `","trial_vertical":"enterprise_self_serve"}`)
		req := httptest.NewRequest(http.MethodPost, "/api/v1/license/activate", body)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, req)
		return rec
	}

	// A Plus trial key claiming the enterprise vertical is refused,
	// and the refusal consumes nothing: the key stays unused and no
	// subscription is minted, so the holder can still activate the
	// trial they were actually issued.
	seedTrialKey(t, app, "OZ-TRIAL-ENTGATE1", "plus", "unused", "2099-12-31 23:59:59.000Z")
	rec := activate("OZ-TRIAL-ENTGATE1", "entgate-plus@example.com", "entgateplus0001")
	if rec.Code != http.StatusForbidden {
		t.Fatalf("plus trial key + enterprise_self_serve: expected 403, got %d: %s", rec.Code, rec.Body.String())
	}
	keyRec, err := app.FindFirstRecordByData("license_keys", "key", "OZ-TRIAL-ENTGATE1")
	if err != nil {
		t.Fatalf("trial key not found: %v", err)
	}
	if keyRec.GetString("status") != "unused" {
		t.Errorf("refused activation must not consume the key, status=%q", keyRec.GetString("status"))
	}
	subs, err := app.FindRecordsByFilter("subscriptions", "tier_key = 'enterprise'", "", 0, 0)
	if err != nil {
		t.Fatalf("subscription query failed: %v", err)
	}
	if len(subs) != 0 {
		t.Errorf("refused activation minted %d enterprise subscription(s)", len(subs))
	}

	// The approval-code flow's own key (tier_key=enterprise) still
	// mints the 30-day Enterprise trial through the same vertical.
	seedTrialKey(t, app, "OZ-TRIAL-ENTGATE2", "enterprise", "unused", "2099-12-31 23:59:59.000Z")
	rec = activate("OZ-TRIAL-ENTGATE2", "entgate-ent@example.com", "entgateent00001")
	if rec.Code != http.StatusOK {
		t.Fatalf("enterprise trial key + enterprise_self_serve: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("failed to parse response: %v", err)
	}
	payloadStr, ok := resp["signed_payload"].(string)
	if !ok {
		t.Fatal("expected signed_payload in response")
	}
	var sp SubscriptionPayload
	if err := json.Unmarshal([]byte(payloadStr), &sp); err != nil {
		t.Fatalf("failed to parse signed_payload: %v", err)
	}
	if sp.TierKey != "enterprise" {
		t.Errorf("expected enterprise tier, got %q", sp.TierKey)
	}
}
