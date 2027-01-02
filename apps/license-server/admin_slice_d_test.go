package main

// Slice D: admin/tenant lifecycle/erasure + PII logging hardening.
// Red-first pins for: malformed admin bodies silently minting/renewing,
// unbounded renew/grant horizons, tier-override false success without
// re-sign, bulk full license keys in the tenant list, revoked tenants
// keeping live sessions (incl. admin sessions), erasure leaving
// provider-linked unused keys activatable, and full keys in stats.

import (
	"encoding/json"
	"net/http"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

const sliceDAdmin = "Bearer secret-admin-key"

func TestSliceD_MaskSanitizesControlCharsAndEmail(t *testing.T) {
	got := maskLicenseKey("OZ-PRO-ABCD-EFGH-JKMN-\nFAKELOG")
	if strings.ContainsAny(got, "\n\r\t") {
		t.Errorf("maskLicenseKey emitted control chars into log stream: %q", got)
	}
	if m := maskEmail("Person.Name@example.com"); strings.Contains(m, "Person.Name") || !strings.Contains(m, "@example.com") {
		t.Errorf("maskEmail = %q, want local part masked, domain kept", m)
	}
	if m := maskEmail("not-an-email\nFAKE"); strings.ContainsAny(m, "\n\r") || strings.Contains(m, "not-an-email") {
		t.Errorf("maskEmail leaked malformed input: %q", m)
	}
}

func TestSliceD_EnterpriseMalformedBodyDoesNotMint(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	for _, body := range []string{`{not json`, `{"email":"bad\naddr@example.com"}`, `{"custom_code":"AB\nCDEFGH"}`} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/enterprise-codes", sliceDAdmin, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("body %q: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
	}
	rows, _ := app.FindRecordsByFilter("enterprise_approvals", "id != ''", "", 0, 0)
	if len(rows) != 0 {
		t.Errorf("malformed bodies minted %d approval codes, want 0", len(rows))
	}
}

func TestSliceD_AddonRemoveOversizedIDIs400(t *testing.T) {
	_, mux := dashboardMux(t)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	body := `{"license_key":"OZ-PRO-AAAA-BBBB-CCCC-DDDD","addon_id":"` + strings.Repeat("a", 65) + `"}`
	rec := doJSON(mux, http.MethodDelete, "/api/v1/admin/license-addons", sliceDAdmin, body)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("oversized addon_id on remove: got %d, want 400 (%s)", rec.Code, rec.Body.String())
	}
}

func TestSliceD_RenewRejectsMalformedAndUnbounded(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "renew-sliced@test.com")
	seededExpiry := formatDateField(findSubFor(t, app, tenantID), "expires_at")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	for _, body := range []string{`{oops`, `{"days":-5}`, `{"days":99999}`, "{\"expires_at\":\"" + beyondCapTestDate() + "\"}"} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenantID+"/renew", sliceDAdmin, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("renew body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
	}
	sub := findSubFor(t, app, tenantID)
	if got := formatDateField(sub, "expires_at"); got != seededExpiry {
		t.Errorf("rejected renews mutated expiry to %s, want seeded %s", got, seededExpiry)
	}
}

func TestSliceD_TierOverrideNoSubIsNotFalseSuccessAndResigns(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	bare := seedLifecycleTenant(t, app, "bare-sliced@test.com", "active")
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+bare.Id+"/tier-override", sliceDAdmin,
		`{"tier_key":"premium","reason":"probe"}`)
	if rec.Code == http.StatusOK {
		t.Errorf("tier-override with no subscription reported success: %s", rec.Body.String())
	}

	tenantID, _ := seedDashboardTenant(t, app, "override-sliced@test.com")
	rec = doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenantID+"/tier-override", sliceDAdmin,
		`{"tier_key":"premium","reason":"upgrade"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("tier-override: got %d (%s)", rec.Code, rec.Body.String())
	}
	sub := findSubFor(t, app, tenantID)
	var payload map[string]any
	if err := json.Unmarshal([]byte(sub.GetString("signed_payload")), &payload); err != nil {
		t.Fatalf("signed_payload not JSON: %v", err)
	}
	if payload["tier_key"] != "premium" {
		t.Errorf("signed payload tier_key = %v, want premium (row/payload diverged)", payload["tier_key"])
	}
	if sub.GetInt("max_stores") != 5 {
		t.Errorf("max_stores = %d, want premium quota 5", sub.GetInt("max_stores"))
	}
}

func TestSliceD_ListTenantsMasksLicenseKeys(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "list-sliced@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	seedErasureRecord(t, app, "license_keys", map[string]any{
		"key": "OZ-PRO-LIST-LIST-LIST-LIST", "tier_key": "pro", "status": "activated",
		"expires_at": futureTestExpiryRFC3339(), "activated_by": tenantID,
	})
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/tenants", sliceDAdmin, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("list: got %d (%s)", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "OZ-PRO-LIST-LIST-LIST-LIST") {
		t.Errorf("tenant list leaked a full license key: %s", rec.Body.String())
	}
}

func TestSliceD_RevokeDropsSessionsAndRevokedAdminSessionDenied(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", "admin-sliced@test.com")
	tenantID, _ := seedDashboardTenant(t, app, "victim-sliced@test.com")
	webOtpStore.createSession(hashWebToken("slice-d-victim-token"), tenantID)
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenantID+"/revoke", sliceDAdmin, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("revoke: got %d (%s)", rec.Code, rec.Body.String())
	}
	if got := webOtpStore.getSession(hashWebToken("slice-d-victim-token")); got != "" {
		t.Errorf("revoked tenant kept a live web session (%q)", got)
	}

	admin := seedLifecycleTenant(t, app, "admin-sliced@test.com", "revoked")
	webOtpStore.createSession(hashWebToken("slice-d-admin-token"), admin.Id)
	rec = doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer slice-d-admin-token", "")
	if rec.Code == http.StatusOK {
		t.Errorf("revoked admin tenant session still authorized for stats")
	}
}

func TestSliceD_GrantRegionPatchBounds(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	tenant := seedLifecycleTenant(t, app, "bounds-sliced@test.com", "active")

	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenant.Id+"/grant-subscription", sliceDAdmin,
		`{"tier_key":"pro","months":9999,"reason":"probe"}`)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("grant months=9999: got %d, want 400 (%s)", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenant.Id+"/region", sliceDAdmin,
		`{"region":"global","reason":"`+strings.Repeat("r", 2000)+`"}`)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("region reason over audit field cap: got %d, want 400 (%s)", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodPatch, "/api/v1/admin/tenants/"+tenant.Id, sliceDAdmin,
		`{"phone":"+62\nFAKELOG"}`)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("patch phone with control chars: got %d, want 400 (%s)", rec.Code, rec.Body.String())
	}
}

func TestSliceD_ErasureRevokesProviderLinkedUnusedKey(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	email := "erase-sliced@test.com"
	tenantID, _ := seedDashboardTenant(t, app, email)
	sub := findSubFor(t, app, tenantID)
	sub.Set("paddle_sub_id", "paddle-sub-sliced")
	if err := app.Save(sub); err != nil {
		t.Fatal(err)
	}
	key := seedErasureRecord(t, app, "license_keys", map[string]any{
		"key": "OZ-PRO-ERAS-ERAS-ERAS-ERAS", "tier_key": "pro", "status": "unused",
		"expires_at": futureTestExpiryRFC3339(), "paddle_sub_id": "paddle-sub-sliced",
		"notes": "paid by " + email,
	})
	other := seedLifecycleTenant(t, app, "other-sliced@test.com", "active")
	seedErasureRecord(t, app, identityCollection, map[string]any{
		"provider": providerGoogle, "subject": "subject-sliced",
		"email_at_provider": email, "tenant": other.Id,
	})

	rec := doJSON(mux, http.MethodDelete, "/api/v1/admin/tenants/"+tenantID, sliceDAdmin,
		`{"confirm_email":"`+email+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("delete: got %d (%s)", rec.Code, rec.Body.String())
	}
	kept, err := app.FindRecordById("license_keys", key.Id)
	if err != nil {
		t.Fatalf("retained key row missing: %v", err)
	}
	if kept.GetString("status") != "revoked" || formatDateField(kept, "revoked_at") == "" {
		t.Errorf("erased tenant key still activatable: status=%q revoked_at=%q",
			kept.GetString("status"), formatDateField(kept, "revoked_at"))
	}
	if kept.GetString("paddle_sub_id") != "" || strings.Contains(kept.GetString("notes"), email) {
		t.Errorf("retained key still linked/identifying: paddle_sub_id=%q notes=%q",
			kept.GetString("paddle_sub_id"), kept.GetString("notes"))
	}
	if n := countWhere(t, app, identityCollection, "email_at_provider = {:v}", map[string]any{"v": email}); n != 0 {
		t.Errorf("identity rows by provider email survived erasure: %d", n)
	}
	var _ *core.Record = kept
}

func TestSliceD_StatsExpiredKeyMaskedAndFound(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenantID, _ := seedDashboardTenant(t, app, "stats-sliced@test.com")
	sub := findSubFor(t, app, tenantID)
	sub.Set("status", "expired")
	sub.Set("paddle_sub_id", "paddle-sub-stats")
	if err := app.Save(sub); err != nil {
		t.Fatal(err)
	}
	seedErasureRecord(t, app, "license_keys", map[string]any{
		"key": "OZ-PRO-STAT-STAT-STAT-STAT", "tier_key": "pro", "status": "activated",
		"expires_at": futureTestExpiryRFC3339(), "activated_by": tenantID,
		"paddle_sub_id": "paddle-sub-stats",
	})
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", sliceDAdmin, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("stats: got %d (%s)", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "OZ-PRO-STAT-STAT-STAT-STAT") {
		t.Errorf("stats leaked a full license key")
	}
	if !strings.Contains(rec.Body.String(), "expired_active") {
		t.Errorf("stats missed expired sub with still-activated key: %s", rec.Body.String())
	}
}
