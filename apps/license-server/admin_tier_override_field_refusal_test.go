package main

// Admin tier-override field-presence refusals: tier_key is required
// and reason is the optional audit trail, so {"tier_key":"premium"}
// and an explicit empty reason are legitimate. But a body carrying
// an instruction the decoder cannot see used to apply the tier
// change anyway: a misspelled or null reason silently dropped the
// audit trail, an unknown extra field (e.g. months) was ignored
// while the operator believed the override constrained, and a
// whitespace-only reason recorded an audit entry that says nothing,
// and duplicate keys silently resolved last-wins (tier_key plus then
// enterprise granted enterprise, a duplicated reason kept only the
// second audit entry).
// A misspelled, null, empty or missing tier_key already refused via
// the empty check; those refusals must name the field. Such bodies
// must refuse 400 and leave the subscription untouched, because a
// tier override re-signs the payload at the new tier's quotas: an
// override applied on a misread body is a live entitlement change
// nobody described.

import (
	"net/http"
	"strings"
	"testing"
)

func TestAdminTierOverride_MisspelledOrNullFieldRefusesInsteadOfApplying(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "tier-override-field-refusal@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	auth := "Bearer " + "secret-admin-key"
	url := "/api/v1/admin/tenants/" + tenantID + "/tier-override"

	cases := []struct {
		body string
		want string
	}{
		{`{"tier_key":"premium","reson":"paid upgrade"}`, "reson"},
		{`{"tier_key":"premium","reason":null}`, "reason"},
		{`{"tier_key":"premium","months":12}`, "months"},
		{`{"tier_key":"premium","reason":"   "}`, "reason"},
		{`{"tier_ke":"premium","reason":"paid upgrade"}`, "tier_ke"},
		{`{"tier_key":null,"reason":"paid upgrade"}`, "tier_key"},
		{`{"tier_key":"","reason":"paid upgrade"}`, "tier_key"},
		{`{"reason":"paid upgrade"}`, "tier_key"},
		{`null`, "invalid JSON body"},
		{``, "invalid JSON body"},
		{`{"tier_key":"premium","reason":"paid upgrade"} {"tier_key":"enterprise"}`, "invalid JSON body"},
		{`{"tier_key":"plus","tier_key":"enterprise","reason":"paid upgrade"}`, "duplicate field tier_key"},
		{`{"tier_key":"premium","reason":"paid upgrade","reason":"gift"}`, "duplicate field reason"},
	}
	for _, tc := range cases {
		rec := doJSON(mux, http.MethodPost, url, auth, tc.body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("tier-override body %s: got %d, want 400 (%s)", tc.body, rec.Code, rec.Body.String())
			continue
		}
		if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("tier-override body %s: refusal %s does not name %q", tc.body, rec.Body.String(), tc.want)
		}
	}
	sub := findSubFor(t, app, tenantID)
	if sub.GetString("tier_key") != "pro" {
		t.Errorf("refused tier-overrides changed tier to %q, want seeded pro", sub.GetString("tier_key"))
	}
	if sub.GetString("signature") != "test" {
		t.Errorf("refused tier-overrides re-signed the subscription (signature=%q)", sub.GetString("signature"))
	}

	// Explicit valid spellings still apply: with a reason, with the
	// optional reason omitted, and with an explicit empty reason.
	for _, tc := range []struct{ body, wantTier string }{
		{`{"tier_key":"premium","reason":"paid upgrade"}`, "premium"},
		{`{"tier_key":"plus"}`, "plus"},
		{`{"tier_key":"pro","reason":""}`, "pro"},
	} {
		rec := doJSON(mux, http.MethodPost, url, auth, tc.body)
		if rec.Code != http.StatusOK {
			t.Errorf("valid tier-override body %s: got %d, want 200 (%s)", tc.body, rec.Code, rec.Body.String())
			continue
		}
		if got := findSubFor(t, app, tenantID).GetString("tier_key"); got != tc.wantTier {
			t.Errorf("valid tier-override body %s: tier = %q, want %q", tc.body, got, tc.wantTier)
		}
	}
}
