package main

// Admin set-region field-presence refusals: region and reason are
// both required, but a body carrying an instruction the decoder
// cannot see used to move the tenant anyway: an unknown extra field
// (e.g. residency) was ignored while the operator believed it
// constrained the move, a case-variant "Region" key matched the
// struct field only by encoding/json's case-insensitive fallback
// (a spelling no other admin handler accepts), null region/reason
// decoded to "" and refused only by accident of the downstream
// checks without naming the null, a null body decoded to the zero
// request, and a second trailing JSON object was never read. Such
// bodies must refuse 400, name the field, and write nothing — no
// region change and no audit event — because this endpoint moves
// data residency: a move applied on a misread body is a residency
// change nobody described, with an audit trail that does not match
// what the operator sent. Mirrors the admin grant-subscription /
// update-tenant field refusals in the same file. (The tenant-lock
// serialization of this handler is pinned separately in
// admin_set_region_lock_test.go.)

import (
	"net/http"
	"strings"
	"testing"
)

func TestAdminSetRegion_UnknownOrNullFieldRefusesInsteadOfMoving(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	cases := []struct {
		body string
		want string
	}{
		{`{"region":"global","reason":"placement","residency":"eu"}`, "residency"},
		{`{"region":"global","reason":"placement","reson":"paid"}`, "reson"},
		{`{"Region":"global","reason":"placement"}`, "Region"},
		{`{"region":"global","Reason":"placement"}`, "Reason"},
		{`{"region":null,"reason":"placement"}`, "region"},
		{`{"region":"global","reason":null}`, "reason"},
		{`{"region":"global","region":"global","reason":"placement"}`, "duplicate field region"},
		{`{"region":"global","reason":"placement","reason":"other"}`, "duplicate field reason"},
		{`null`, "invalid JSON body"},
		{``, "invalid JSON body"},
		{`{"region":"global","reason":"placement"} {"region":"eu"}`, "invalid JSON body"},
	}
	for i, tc := range cases {
		// Fresh tenant per case: a wrongly-applied move sets
		// region=global, and reusing one tenant would let the
		// idempotent already-there 200 mask whether later bodies
		// move or refuse.
		tenant := seedLifecycleTenant(t, app,
			"region-field-refusal-"+strings.Repeat("x", i+1)+"@test.com", "active")
		url := "/api/v1/admin/tenants/" + tenant.Id + "/region"
		rec := doJSON(mux, http.MethodPost, url, lifecycleAdminKey, tc.body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("set-region body %s: got %d, want 400 (%s)", tc.body, rec.Code, rec.Body.String())
		} else if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("set-region body %s: refusal %s does not name %q", tc.body, rec.Body.String(), tc.want)
		}
		updated, err := app.FindRecordById("tenants", tenant.Id)
		if err != nil {
			t.Fatalf("reload tenant: %v", err)
		}
		if got := updated.GetString("region"); got != "" {
			t.Errorf("set-region body %s: refused move set region to %q, want unset", tc.body, got)
		}
		events, err := app.FindRecordsByFilter(tenantRegionEventsCollection,
			"tenant_id = {:tid}", "", 0, 0, map[string]any{"tid": tenant.Id})
		if err != nil {
			t.Fatalf("list region events: %v", err)
		}
		if len(events) != 0 {
			t.Errorf("set-region body %s: refused move wrote %d audit events, want 0", tc.body, len(events))
		}
	}

	// The exact valid spelling still moves the tenant.
	fresh := seedLifecycleTenant(t, app, "region-field-valid@test.com", "active")
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/tenants/"+fresh.Id+"/region", lifecycleAdminKey,
		`{"region":"global","reason":"placement"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("valid set-region body: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
	updated, err := app.FindRecordById("tenants", fresh.Id)
	if err != nil {
		t.Fatalf("reload tenant: %v", err)
	}
	if got := updated.GetString("region"); got != regionGlobal {
		t.Errorf("valid set-region body: region = %q, want %q", got, regionGlobal)
	}
}
