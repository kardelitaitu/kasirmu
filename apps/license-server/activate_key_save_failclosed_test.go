package main

// Activate key-consumption persistence failure: handleActivate saved
// the new subscription, then only logged a failure to mark the
// purchased key activated and still returned 200 with the signed
// payload. The key row stayed "unused", so the same key could be
// replayed to mint another subscription — one purchase, two terms
// (the activate twin of the renew fix). The webhook-reuse branch had
// the identical swallow. Both must fail closed: 500, no payload, no
// subscription change, key legitimately unused for one healthy retry.

import (
	"net/http"
	"strings"
	"testing"
)

func TestActivate_KeyMarkSaveDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "actkeyfail00001"
	apiKey := "actkeyfailkey01"
	licenseKey := "actkeyfailkey01-key"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedLicenseKey(t, app, licenseKey, "pro", "unused", "2099-12-31 23:59:59.000Z")

	body := `{"key":"` + licenseKey + `","email":"` + tenantID + `@example.com","machine_id":"actkeyfailmach1"}`

	faulty := &sliceMFaultApp{App: app, failSave: "license_keys"}
	e, rec := sliceMEvent(faulty, http.MethodPost, "/api/v1/license/activate", "Bearer "+apiKey, body)
	if err := handleActivate(faulty)(e); err != nil {
		t.Fatalf("faulty /activate returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty /activate = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("faulty /activate granted a signed subscription: %s", rec.Body.String())
	}
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscriptions: %v", err)
	}
	if len(subs) != 0 {
		t.Fatalf("after faulty /activate subs = %d, want 0 (rolled back)", len(subs))
	}
	keyRec, err := app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query key: %v", err)
	}
	if keyRec.GetString("status") != "unused" {
		t.Fatalf("after faulty /activate key status = %q, want unused for one healthy retry",
			keyRec.GetString("status"))
	}

	// Healthy retry with the same key succeeds exactly once.
	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/activate", "Bearer "+apiKey, body)
	if err := handleActivate(app)(e); err != nil {
		t.Fatalf("healthy /activate: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("healthy /activate = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("healthy /activate missing signed_payload: %s", rec.Body.String())
	}
	keyRec, err = app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query key after healthy /activate: %v", err)
	}
	if keyRec.GetString("status") != "activated" {
		t.Fatalf("after healthy /activate key status = %q, want activated", keyRec.GetString("status"))
	}

	// Replay is a re-activation of the same subscription, never a
	// second minted term.
	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/activate", "Bearer "+apiKey, body)
	if err := handleActivate(app)(e); err != nil {
		t.Fatalf("replay /activate: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("replay /activate = %d, want 200 re-activation: %s", rec.Code, rec.Body.String())
	}
	subs, err = app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscriptions after replay: %v", err)
	}
	if len(subs) != 1 {
		t.Fatalf("after replay subs = %d, want exactly 1", len(subs))
	}
}

func TestActivate_WebhookKeyMarkSaveDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "actwhkfail00001"
	apiKey := "actwhkfailkey01"
	licenseKey := "actwhkfailkey01-key"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedLicenseKey(t, app, licenseKey, "pro", "unused", "2099-12-31 23:59:59.000Z")
	keyRec, err := app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query seeded key: %v", err)
	}
	keyRec.Set("paddle_sub_id", "sub_actwhkfail01")
	if err := app.Save(keyRec); err != nil {
		t.Fatalf("mark key webhook-issued: %v", err)
	}

	body := `{"key":"` + licenseKey + `","email":"` + tenantID + `@example.com","machine_id":"actwhkfailmach1"}`

	faulty := &sliceMFaultApp{App: app, failSave: "license_keys"}
	e, rec := sliceMEvent(faulty, http.MethodPost, "/api/v1/license/activate", "", body)
	if err := handleActivate(faulty)(e); err != nil {
		t.Fatalf("faulty webhook /activate returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty webhook /activate = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("faulty webhook /activate granted a signed subscription: %s", rec.Body.String())
	}
	keyRec, err = app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query key: %v", err)
	}
	if keyRec.GetString("status") != "unused" {
		t.Fatalf("after faulty webhook /activate key status = %q, want unused for one healthy retry",
			keyRec.GetString("status"))
	}

	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/activate", "", body)
	if err := handleActivate(app)(e); err != nil {
		t.Fatalf("healthy webhook /activate: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("healthy webhook /activate = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	keyRec, err = app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query key after healthy webhook /activate: %v", err)
	}
	if keyRec.GetString("status") != "activated" {
		t.Fatalf("after healthy webhook /activate key status = %q, want activated", keyRec.GetString("status"))
	}
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscriptions: %v", err)
	}
	if len(subs) != 1 {
		t.Fatalf("webhook reuse subs = %d, want the original 1", len(subs))
	}
}
