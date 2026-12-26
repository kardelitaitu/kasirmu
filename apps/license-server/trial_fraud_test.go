package main

import (
	"net/http"
	"strings"
	"testing"
)

// Erasure must not reset the trial lock: after a tenant is erased, the
// same email (even on a new device) and the same device (even under a
// new email) are refused a fresh trial, via retained salted hashes that
// carry no readable PII.
func TestErasedTenantCannotReclaimTrial(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	const email = "trial-erase@test.com"
	tenantID, _ := seedDashboardTenant(t, app, email)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	seedErasureRecord(t, app, "trial_registrations", map[string]any{
		"hardware_fingerprint": trialFP1, "first_seen_at": "2026-01-01T00:00:00Z",
		"trial_expires_at": "2026-01-15T00:00:00Z", "platform": "linux",
		"app_version": "0.0.43", "tenant_id": tenantID,
	})
	seedErasureRecord(t, app, "trial_claims", map[string]any{
		"claim_hash": strings.Repeat("a", 64), "email": email, "device_id": trialFP1,
		"tenant_id": tenantID, "claim_count": 1,
		"first_claimed_at": "2026-01-01T00:00:00Z", "last_claimed_at": "2026-01-01T00:00:00Z",
	})

	rec := doJSON(mux, http.MethodDelete, "/api/v1/admin/tenants/"+tenantID, lifecycleAdminKey,
		`{"confirm_email":"`+email+`","reason":"erasure"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("erase: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}

	rows, err := app.FindRecordsByFilter(trialFraudCollection, "kind != {:salt}", "", 0, 0, map[string]any{"salt": "salt"})
	if err != nil {
		t.Fatalf("fraud rows: %v", err)
	}
	if len(rows) == 0 {
		t.Fatal("no fraud-prevention hashes retained after erasure")
	}
	for _, row := range rows {
		for _, field := range []string{"hash", "kind"} {
			v := row.GetString(field)
			if strings.Contains(v, email) || strings.Contains(v, trialFP1) || strings.Contains(v, "trial-erase") {
				t.Errorf("retained %s leaks PII: %q", field, v)
			}
		}
		if len(row.GetString("hash")) != 64 {
			t.Errorf("hash not 64 hex: %q", row.GetString("hash"))
		}
	}

	rec = doJSON(mux, http.MethodPost, trialPath, "",
		`{"hardware_fingerprint":"`+trialFP2+`","platform":"linux","app_version":"0.0.43","email":"`+email+`"}`)
	if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "TRIAL_ALREADY_CLAIMED") {
		t.Fatalf("same email new device: expected 403 TRIAL_ALREADY_CLAIMED, got %d: %s", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodPost, trialPath, "",
		`{"hardware_fingerprint":"`+trialFP1+`","platform":"linux","app_version":"0.0.43","email":"fresh@test.com"}`)
	if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "TRIAL_ALREADY_CLAIMED") {
		t.Fatalf("same device new email: expected 403 TRIAL_ALREADY_CLAIMED, got %d: %s", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodPost, trialPath, "",
		`{"hardware_fingerprint":"0123456789abcde","platform":"linux","app_version":"0.0.43","email":"unrelated@test.com"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("unrelated claim: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
}

// A tenant who never claimed a trial retains no hashes: erasure must
// not block their first trial afterwards.
func TestErasedPaidTenantCanStillClaimFirstTrial(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	const email = "paid-erase@test.com"
	tenantID, _ := seedDashboardTenant(t, app, email)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	rec := doJSON(mux, http.MethodDelete, "/api/v1/admin/tenants/"+tenantID, lifecycleAdminKey,
		`{"confirm_email":"`+email+`","reason":"erasure"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("erase: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodPost, trialPath, "",
		`{"hardware_fingerprint":"`+trialFP2+`","platform":"linux","app_version":"0.0.43","email":"`+email+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("first trial after erasure: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
}
