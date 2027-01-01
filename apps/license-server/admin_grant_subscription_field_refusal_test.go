package main

// Admin grant-subscription field-presence refusals: tier_key and
// reason are required, exactly one of months/expires_at constrains
// the term (months omitted defaults to 12). But a body carrying an
// instruction the decoder cannot see used to grant anyway: a
// misspelled "month":6 silently granted the 12-month default, an
// unknown extra field (e.g. days) was ignored while the operator
// believed the grant constrained, null months/expires_at decoded
// to the zero value and granted the default term, an explicit
// months:0 or empty expires_at did the same, a second trailing
// JSON object was never read, and duplicate keys silently resolved
// last-wins (months 1 then 120 granted the 120-month term, tier_key
// pro then enterprise granted enterprise). Such bodies must
// refuse 400, name the field, and write nothing, because a manual grant creates a
// fully signed subscription and flips the tenant active: a grant
// applied on a misread body is a live entitlement nobody described.
// Mirrors the admin tier-override / renew field refusals.

import (
	"net/http"
	"strings"
	"testing"
	"time"
)

func TestAdminGrantSubscription_MisspelledOrNullFieldRefusesInsteadOfGranting(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	cases := []struct {
		body string
		want string
	}{
		{`{"tier_key":"pro","month":6,"reason":"transfer"}`, "month"},
		{`{"tier_key":"pro","months":6,"reason":"transfer","days":30}`, "days"},
		{`{"tier_key":"pro","months":6,"reason":"transfer","reson":"paid"}`, "reson"},
		{`{"tier_ke":"pro","months":6,"reason":"transfer"}`, "tier_ke"},
		{`{"tier_key":"pro","months":null,"reason":"transfer"}`, "months"},
		{`{"tier_key":"pro","months":6,"expires_at":null,"reason":"transfer"}`, "expires_at"},
		{`{"tier_key":null,"months":6,"reason":"transfer"}`, "tier_key"},
		{`{"tier_key":"pro","months":6,"reason":null}`, "reason"},
		{`{"tier_key":"pro","months":0,"reason":"transfer"}`, "months"},
		{`{"tier_key":"pro","months":6,"expires_at":"","reason":"transfer"}`, "expires_at"},
		{`{"tier_key":"pro","months":6,"reason":"   "}`, "reason"},
		{`null`, "invalid JSON body"},
		{``, "invalid JSON body"},
		{`{"tier_key":"pro","months":6,"reason":"transfer"} {"tier_key":"enterprise"}`, "invalid JSON body"},
		{`{"tier_key":"pro","months":1,"months":120,"reason":"transfer"}`, "duplicate field months"},
		{`{"tier_key":"pro","tier_key":"enterprise","months":6,"reason":"transfer"}`, "duplicate field tier_key"},
		{`{"tier_key":"pro","months":6,"reason":"transfer","reason":"gift"}`, "duplicate field reason"},
	}
	for i, tc := range cases {
		// Fresh tenant per case: a wrongly-applied grant creates an
		// active subscription, and reusing one tenant would let the
		// stacking 409 mask whether later bodies grant or refuse.
		tenant := seedLifecycleTenant(t, app,
			"grant-field-refusal-"+strings.Repeat("x", i+1)+"@test.com", "revoked")
		url := "/api/v1/admin/tenants/" + tenant.Id + "/grant-subscription"
		rec := doJSON(mux, http.MethodPost, url, lifecycleAdminKey, tc.body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("grant body %s: got %d, want 400 (%s)", tc.body, rec.Code, rec.Body.String())
		} else if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("grant body %s: refusal %s does not name %q", tc.body, rec.Body.String(), tc.want)
		}
		if sub := findSubFor(t, app, tenant.Id); sub != nil {
			t.Errorf("grant body %s: refused grant created a subscription: %s", tc.body, sub.Id)
		}
		updated, _ := app.FindRecordById("tenants", tenant.Id)
		if updated.GetString("status") != "revoked" {
			t.Errorf("grant body %s: refused grant flipped tenant status to %q, want revoked",
				tc.body, updated.GetString("status"))
		}
	}

	// Explicit valid spellings still grant: months, an exact
	// expires_at, and months omitted (the 12-month default). Each
	// needs its own tenant: an active grant refuses stacking.
	valid := []struct {
		email string
		body  string
	}{
		{"grant-field-valid-months@test.com", `{"tier_key":"pro","months":6,"reason":"transfer"}`},
		{"grant-field-valid-date@test.com", `{"tier_key":"pro","expires_at":"` + time.Now().UTC().AddDate(0, 7, 0).Format("2006-01-02") + `","reason":"transfer"}`},
		{"grant-field-valid-default@test.com", `{"tier_key":"pro","reason":"transfer"}`},
	}
	for _, tc := range valid {
		fresh := seedLifecycleTenant(t, app, tc.email, "revoked")
		rec := doJSON(mux, http.MethodPost,
			"/api/v1/admin/tenants/"+fresh.Id+"/grant-subscription", lifecycleAdminKey, tc.body)
		if rec.Code != http.StatusOK {
			t.Errorf("valid grant body %s: got %d, want 200 (%s)", tc.body, rec.Code, rec.Body.String())
			continue
		}
		if sub := findSubFor(t, app, fresh.Id); sub == nil {
			t.Errorf("valid grant body %s: no subscription created", tc.body)
		}
	}
}
