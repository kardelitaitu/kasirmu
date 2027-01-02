package main

// Tenant-facing body strictness: the admin decoders refuse duplicate
// keys, unknown fields, and trailing JSON instead of resolving them
// last-wins / ignoring them, but the tenant doors that move money or
// freeze paid time still decoded plainly. A body that says two things
// ({"pause_months":1,"pause_months":3}), carries an instruction the
// struct cannot see ({"amount":1} on a checkout), or appends a second
// object nobody reads must refuse 400 before any state change, exactly
// like a malformed body. Legitimate producer shapes are unchanged:
// the Rust client sends only the struct fields, the website checkout
// sends tier_key/period/bundle, and web pause still ignores a body
// tenant_id (the session names the tenant).

import (
	"fmt"
	"net/http"
	"testing"
	"time"
)

func TestPause_DuplicateUnknownTrailingBodyRefusesAndStaysActive(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	bodies := []string{
		`{"pause_months":1,"pause_months":3}`,
		`{"pause_months":1,"months":3}`,
		`{"pause_months":1} {"pause_months":3}`,
		`{"Pause_Months":1}`,
	}
	for i, body := range bodies {
		tenantID := fmt.Sprintf("pausdup%08d", i+1)
		apiKey := fmt.Sprintf("pausdupkey%05d", i+1)
		seedTenant(t, app, tenantID, apiKey, "active")
		seedSubscriptionForPause(t, app, tenantID, "plus", "active")

		rec := servePost(t, se, "/api/v1/license/pause", "Bearer "+apiKey, nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("pause body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
		if sub := webResumeSub(t, app, tenantID); sub.GetString("status") != "active" {
			t.Errorf("pause body %s: subscription status = %q, want active (refused body must not freeze paid time)",
				body, sub.GetString("status"))
		}
	}
}

func TestWebPause_DuplicateUnknownTrailingBodyRefusesAndStaysActive(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	bodies := []string{
		`{"pause_months":1,"pause_months":3}`,
		`{"pause_months":1,"months":3}`,
		`{"pause_months":1} {"pause_months":3}`,
	}
	for i, body := range bodies {
		tenantID := fmt.Sprintf("webpdup%08d", i+1)
		token := seedWebResumeTenant(t, app, tenantID, "active", time.Time{}, time.Time{})

		rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("web pause body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
		if sub := webResumeSub(t, app, tenantID); sub.GetString("status") != "active" {
			t.Errorf("web pause body %s: subscription status = %q, want active",
				body, sub.GetString("status"))
		}
	}
}

func TestMidtransSnap_DuplicateUnknownTrailingBodyRefusesBeforeIntent(t *testing.T) {
	resetRateLimiters()
	setMidtransEnv(t)
	t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year")
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "snapdup00000001", "snap-dup-key-0001", "active")
	token := "snap-dup-session-token"
	webOtpStore.createSession(hashWebToken(token), "snapdup00000001")

	snapCalls := 0
	orig := createMidtransSnap
	createMidtransSnap = func(charge midtransSnapCharge) (midtransSnapResult, error) {
		snapCalls++
		return midtransSnapResult{Token: "snap-tok"}, nil
	}
	defer func() { createMidtransSnap = orig }()

	bodies := []string{
		`{"tier_key":"plus","period":"month","period":"year"}`,
		`{"tier_key":"plus","period":"month","amount":1}`,
		`{"tier_key":"plus","period":"month"} {"tier_key":"enterprise","period":"year"}`,
	}
	for _, body := range bodies {
		rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("snap body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
	}
	if snapCalls != 0 {
		t.Errorf("refused checkout bodies reached Snap %d time(s), want 0", snapCalls)
	}
	if n := countRecords(t, app, midtransCheckoutIntentCollection); n != 0 {
		t.Errorf("refused checkout bodies recorded %d intents, want 0", n)
	}
}

func TestEnterpriseTrial_DuplicateUnknownTrailingBodyRefusesAndKeepsCode(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	for i, bodyFmt := range []string{
		`{"approval_code":"%s","email":"someone-else@test.com","email":"%s"}`,
		`{"approval_code":"%s","email":"%s","days":365}`,
		`{"approval_code":"%s","email":"%s"} {"approval_code":"ENT-OTHER-CODE"}`,
	} {
		code := fmt.Sprintf("ENT-DUPSTRICT-%d", i+1)
		email := fmt.Sprintf("entdup%d@test.com", i+1)
		seedApprovalCode(t, app, code, email, "unused")
		body := fmt.Sprintf(bodyFmt, code, email)

		rec := servePost(t, se, "/api/v1/license/enterprise-trial", "", nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("enterprise body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
		codeRec, err := app.FindFirstRecordByData("enterprise_approvals", "code", code)
		if err != nil {
			t.Fatalf("find approval code %q: %v", code, err)
		}
		if codeRec.GetString("status") != "unused" {
			t.Errorf("enterprise body %s: code status = %q, want unused (refused body must not spend the code)",
				body, codeRec.GetString("status"))
		}
		if _, err := app.FindFirstRecordByData("tenants", "email", email); err == nil {
			t.Errorf("enterprise body %s: tenant created on refused body", body)
		}
	}
}

func TestRenew_DuplicateUnknownTrailingBodyRefusesAndKeepsKey(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	for i, bodyFmt := range []string{
		`{"tenant_id":"%s","key":"OZ-RNW-FAKE-KEY","key":"%s"}`,
		`{"tenant_id":"%s","key":"%s","days":3650}`,
		`{"tenant_id":"%s","key":"%s"} {"key":"OZ-RNW-FAKE-KEY"}`,
	} {
		tenantID := fmt.Sprintf("rnwdup%09d", i+1)
		apiKey := fmt.Sprintf("rnwdupkey%05d", i+1)
		key := fmt.Sprintf("OZ-RNW-DUP-%04d", i+1)
		seedTenant(t, app, tenantID, apiKey, "active")
		seedSubscription(t, app, tenantID, "pro", "active")
		seedLicenseKey(t, app, key, "pro", "unused", futureTestExpiryRFC3339())
		body := fmt.Sprintf(bodyFmt, tenantID, key)

		rec := servePost(t, se, "/api/v1/license/renew", "Bearer "+apiKey, nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("renew body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
		keyRec, err := app.FindFirstRecordByData("license_keys", "key", key)
		if err != nil {
			t.Fatalf("find license key %q: %v", key, err)
		}
		if keyRec.GetString("status") != "unused" {
			t.Errorf("renew body %s: key status = %q, want unused (refused body must not consume the key)",
				body, keyRec.GetString("status"))
		}
		subs, err := app.FindRecordsByFilter("subscriptions",
			"tenant_id = {:tid}", "-starts_at", 10, 0, map[string]any{"tid": tenantID})
		if err != nil {
			t.Fatalf("subscription lookup: %v", err)
		}
		if len(subs) != 1 {
			t.Errorf("renew body %s: subscriptions = %d, want 1 (no replacement row on refused body)",
				body, len(subs))
		}
	}
}

func TestActivate_DuplicateUnknownTrailingBodyRefusesAndKeepsKey(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	for i, bodyFmt := range []string{
		`{"key":"%s","email":"someone-else@test.com","email":"%s","machine_id":"actdupmachine0%d"}`,
		`{"key":"%s","email":"%s","machine_id":"actdupmachine0%d","days":3650}`,
		`{"key":"%s","email":"%s","machine_id":"actdupmachine0%d"} {"key":"OZ-ACT-FAKE-KEY"}`,
	} {
		key := fmt.Sprintf("OZ-ACT-DUP-%04d", i+1)
		email := fmt.Sprintf("actdup%d@test.com", i+1)
		seedLicenseKey(t, app, key, "pro", "unused", futureTestExpiryRFC3339())
		body := fmt.Sprintf(bodyFmt, key, email, i+1)

		rec := servePost(t, se, "/api/v1/license/activate", "", nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("activate body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
		keyRec, err := app.FindFirstRecordByData("license_keys", "key", key)
		if err != nil {
			t.Fatalf("find license key %q: %v", key, err)
		}
		if keyRec.GetString("status") != "unused" {
			t.Errorf("activate body %s: key status = %q, want unused (refused body must not consume the key)",
				body, keyRec.GetString("status"))
		}
		if _, err := app.FindFirstRecordByData("tenants", "email", email); err == nil {
			t.Errorf("activate body %s: tenant created on refused body", body)
		}
	}
}
