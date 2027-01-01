package main

// Admin renew field-presence refusals: the endpoint's legitimate
// default is an empty/absent body or {} (365 days, pinned by
// TestSliceM_RenewDefaultDaysExtendsByYear). But a body that DOES
// carry an instruction the decoder cannot see -- a misspelled field
// name, an explicit null, days:0, or an empty expires_at -- used to
// decode to the zero value and silently renew for the 365-day
// default instead of the term the operator asked for. That grants a
// year of paid entitlement nobody ordered (or, read the other way,
// replaces a deliberate short extension with a year). Such bodies
// must refuse and leave the subscription untouched.

import (
	"net/http"
	"testing"
)

func TestAdminRenew_MisspelledOrNullFieldRefusesInsteadOfDefaultYear(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "renew-field-refusal@test.com")
	seededExpiry := formatDateField(findSubFor(t, app, tenantID), "expires_at")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	for _, body := range []string{
		`{"day":30}`, // misspelled days
		"{\"expiresAt\":\"" + futureTestDate() + "\"}", // misspelled expires_at
		`{"days":null}`,             // explicit null is not "default"
		`{"expires_at":null}`,       // explicit null is not "default"
		`{"days":0}`,                // zero is outside the stated 1..3650 range
		`{"expires_at":""}`,         // empty date is not "default"
		`{"days":30,"note":"paid"}`, // unknown extra field: instruction not understood
		`null`,                      // explicit null body is not "default"
		`{"days":30,"days":3650}`,   // duplicate days: last-wins would grant 10 years, not 30 days
		"{\"expires_at\":\"" + futureTestDate() + "\",\"expires_at\":\"" + futureTestExpiry().AddDate(1, 0, 0).Format("2006-01-02") + "\"}", // duplicate expires_at last-wins
	} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenantID+"/renew", "Bearer "+"secret-admin-key", body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("renew body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
	}
	sub := findSubFor(t, app, tenantID)
	if got := formatDateField(sub, "expires_at"); got != seededExpiry {
		t.Errorf("refused renews mutated expiry to %s, want seeded %s", got, seededExpiry)
	}
	if sub.GetString("signature") != "test" {
		t.Errorf("refused renews re-signed the subscription (signature=%q)", sub.GetString("signature"))
	}
}
