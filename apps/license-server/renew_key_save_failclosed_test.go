package main

// Renew key-consumption persistence failure: handleRenew saved the
// replacement subscription, then only logged a failure to mark the
// purchased key activated and still returned 200 with the signed
// extension. The key row stayed "unused", so the same key could be
// replayed for another full term — one purchase, two renewals (and
// every retry while the write kept failing stacked another term).
// The three renewal writes (new subscription, expire old, consume
// key) must land atomically or not at all: a failed key write is a
// 500 with no payload and no subscription change, leaving the key
// legitimately unused for exactly one healthy retry.

import (
	"net/http"
	"strings"
	"testing"
)

func TestRenew_KeyMarkSaveDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "rnwkeyfail00001"
	apiKey := "rnwkeyfailkey01"
	licenseKey := "rnwkeyfailkey01-key"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedLicenseKey(t, app, licenseKey, "pro", "unused", "2099-12-31 23:59:59.000Z")

	body := `{"tenant_id":"` + tenantID + `","key":"` + licenseKey + `"}`

	// Faulty first: consuming the key fails, so no extension may be
	// granted and no subscription row may change.
	faulty := &sliceMFaultApp{App: app, failSave: "license_keys"}
	e, rec := sliceMEvent(faulty, http.MethodPost, "/api/v1/license/renew", "Bearer "+apiKey, body)
	if err := handleRenew(faulty)(e); err != nil {
		t.Fatalf("faulty /renew returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty /renew = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("faulty /renew granted a signed extension: %s", rec.Body.String())
	}
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscriptions: %v", err)
	}
	if len(subs) != 1 || subs[0].GetString("status") != "active" {
		t.Fatalf("after faulty /renew subs = %d, want the original 1 active", len(subs))
	}
	keyRec, err := app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query key: %v", err)
	}
	if keyRec.GetString("status") != "unused" {
		t.Fatalf("after faulty /renew key status = %q, want unused for one healthy retry",
			keyRec.GetString("status"))
	}

	// Healthy retry with the same key succeeds exactly once.
	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/renew", "Bearer "+apiKey, body)
	if err := handleRenew(app)(e); err != nil {
		t.Fatalf("healthy /renew: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("healthy /renew = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("healthy /renew missing signed_payload: %s", rec.Body.String())
	}
	keyRec, err = app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query key after healthy /renew: %v", err)
	}
	if keyRec.GetString("status") != "activated" {
		t.Fatalf("after healthy /renew key status = %q, want activated", keyRec.GetString("status"))
	}

	// Replay of the consumed key is refused: one purchase, one term.
	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/renew", "Bearer "+apiKey, body)
	if err := handleRenew(app)(e); err != nil {
		t.Fatalf("replay /renew: %v", err)
	}
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("replay /renew = %d, want 401: %s", rec.Code, rec.Body.String())
	}
}
