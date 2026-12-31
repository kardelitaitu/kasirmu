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
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// postActivateForTest drives handleActivate directly against app (which may
// be a fault-injecting wrapper) and returns the recorded response.
func postActivateForTest(t *testing.T, app core.App, auth, body string) *httptest.ResponseRecorder {
	t.Helper()
	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/activate", auth, body)
	if err := handleActivate(app)(e); err != nil {
		t.Fatalf("/activate returned handler error: %v", err)
	}
	return rec
}

// requireActivateStatus pins the status and, on refusal, that no signed
// payload leaked into the error body.
func requireActivateStatus(t *testing.T, rec *httptest.ResponseRecorder, want int, label string) {
	t.Helper()
	if rec.Code != want {
		t.Fatalf("%s /activate = %d, want %d: %s", label, rec.Code, want, rec.Body.String())
	}
	granted := strings.Contains(rec.Body.String(), "signed_payload")
	if want != http.StatusOK && granted {
		t.Errorf("%s /activate granted a signed subscription: %s", label, rec.Body.String())
	}
	if want == http.StatusOK && !granted {
		t.Errorf("%s /activate missing signed_payload: %s", label, rec.Body.String())
	}
}

func requireTenantSubCount(t *testing.T, app *tests.TestApp, tenantID string, want int, label string) {
	t.Helper()
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		t.Fatalf("query subscriptions: %v", err)
	}
	if len(subs) != want {
		t.Fatalf("%s subs = %d, want %d", label, len(subs), want)
	}
}

func requireKeyStatus(t *testing.T, app *tests.TestApp, licenseKey, want, label string) {
	t.Helper()
	keyRec, err := app.FindFirstRecordByData("license_keys", "key", licenseKey)
	if err != nil {
		t.Fatalf("query key: %v", err)
	}
	if keyRec.GetString("status") != want {
		t.Fatalf("%s key status = %q, want %q", label, keyRec.GetString("status"), want)
	}
}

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
	rec := postActivateForTest(t, faulty, "Bearer "+apiKey, body)
	requireActivateStatus(t, rec, http.StatusInternalServerError, "faulty")
	requireTenantSubCount(t, app, tenantID, 0, "after faulty /activate (rolled back)")
	requireKeyStatus(t, app, licenseKey, "unused", "after faulty /activate")

	// Healthy retry with the same key succeeds exactly once.
	rec = postActivateForTest(t, app, "Bearer "+apiKey, body)
	requireActivateStatus(t, rec, http.StatusOK, "healthy")
	requireKeyStatus(t, app, licenseKey, "activated", "after healthy /activate")

	// Replay is a re-activation of the same subscription, never a
	// second minted term.
	rec = postActivateForTest(t, app, "Bearer "+apiKey, body)
	requireActivateStatus(t, rec, http.StatusOK, "replay")
	requireTenantSubCount(t, app, tenantID, 1, "after replay")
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
	rec := postActivateForTest(t, faulty, "", body)
	requireActivateStatus(t, rec, http.StatusInternalServerError, "faulty webhook")
	requireKeyStatus(t, app, licenseKey, "unused", "after faulty webhook /activate")

	rec = postActivateForTest(t, app, "", body)
	requireActivateStatus(t, rec, http.StatusOK, "healthy webhook")
	requireKeyStatus(t, app, licenseKey, "activated", "after healthy webhook /activate")
	requireTenantSubCount(t, app, tenantID, 1, "webhook reuse (the original)")
}
