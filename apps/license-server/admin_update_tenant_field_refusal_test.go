package main

// Admin update-tenant field-presence refusals: either of email/phone
// may be omitted (and an explicit "" reads as omitted, pinned by
// TestAdminUpdateTenant_BadInput), but a body carrying an instruction
// the decoder cannot see used to edit anyway: a misspelled "emial"
// was ignored while the phone half applied, an unknown field (e.g.
// status) was ignored while the operator believed it set, null
// email/phone decoded to "" and read as omitted while the other half
// applied, a whitespace-only phone silently CLEARED the stored
// number ("" means omitted, "   " meant erase), and a second
// trailing JSON object was never read. Such bodies must refuse 400,
// name the field, and mutate nothing, because the email half is the
// tenant login identity: a contact edit applied on a misread body
// renames (or fails to rename) an account nobody described. Mirrors
// the admin grant-subscription / tier-override / renew refusals.

import (
	"fmt"
	"net/http"
	"strings"
	"testing"
)

func TestAdminUpdateTenant_MisspelledOrNullFieldRefusesInsteadOfEditing(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	seedWithPhone := func(email string) (id, url string) {
		tenant := seedLifecycleTenant(t, app, email, "active")
		tenant.Set("phone", "+62 800-0000")
		if err := app.Save(tenant); err != nil {
			t.Fatalf("seed phone: %v", err)
		}
		return tenant.Id, "/api/v1/admin/tenants/" + tenant.Id
	}

	cases := []struct {
		body string
		want string
	}{
		{`{"emial":"renamed%d@test.com","phone":"+62 999-9999"}`, "emial"},
		{`{"status":"revoked","phone":"+62 999-9999"}`, "status"},
		{`{"phon":"+62 999-9999","email":"renamed%d@test.com"}`, "phon"},
		{`{"email":null,"phone":"+62 999-9999"}`, "email"},
		{`{"phone":null,"email":"renamed%d@test.com"}`, "phone"},
		{`{"phone":"   "}`, "phone"},
		{`{"email":"  ","phone":"+62 999-9999"}`, "email"},
		{`{"phone":123}`, "phone"},
		{`{"email":123,"phone":"+62 999-9999"}`, "email"},
		{`{"phone":"+62 999-9999"} {"email":"renamed%d@test.com"}`, "invalid JSON body"},
		{`{"phone":"+62 999-9999"} garbage`, "invalid JSON body"},
		{`{"email":"renamed%d@test.com","email":"dup-second@test.com"}`, "duplicate field email"},
		{`{"phone":"+62 999-9999","phone":"+62 888-8888"}`, "duplicate field phone"},
		{`null`, "invalid JSON body"},
		{``, "invalid JSON body"},
		{`[]`, "invalid JSON body"},
	}
	for i, tc := range cases {
		// Fresh tenant per case: a wrongly-applied edit renames the
		// row, and reusing one tenant would let an email collision
		// 409 mask whether later bodies edit or refuse. The rename
		// target is per-case unique for the same reason.
		email := fmt.Sprintf("update-field-refusal-%d@test.com", i)
		id, url := seedWithPhone(email)
		body := tc.body
		if strings.Contains(body, "%d") {
			body = fmt.Sprintf(body, i)
		}
		rec := doJSON(mux, http.MethodPatch, url, lifecycleAdminKey, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("patch body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		} else if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("patch body %s: refusal %s does not name %q", body, rec.Body.String(), tc.want)
		}
		updated, err := app.FindRecordById("tenants", id)
		if err != nil {
			t.Fatalf("reload tenant: %v", err)
		}
		if updated.GetString("email") != email {
			t.Errorf("patch body %s: refused edit renamed tenant to %q, want %q",
				body, updated.GetString("email"), email)
		}
		if updated.GetString("phone") != "+62 800-0000" {
			t.Errorf("patch body %s: refused edit set phone to %q, want +62 800-0000",
				body, updated.GetString("phone"))
		}
		if updated.GetString("status") != "active" {
			t.Errorf("patch body %s: refused edit set status to %q, want active",
				body, updated.GetString("status"))
		}
	}

	// Documented valid spellings still edit: phone only, email
	// only, both together, and an explicit "" for the field not
	// being changed (reads as omitted).
	valid := []struct {
		email     string
		body      string
		wantEmail string
		wantPhone string
	}{
		{"update-field-valid-phone@test.com", `{"phone":"+62 811-1111"}`,
			"update-field-valid-phone@test.com", "+62 811-1111"},
		{"update-field-valid-email@test.com", `{"email":"renamed-valid@test.com"}`,
			"renamed-valid@test.com", "+62 800-0000"},
		{"update-field-valid-both@test.com", `{"email":"renamed-both@test.com","phone":"+62 822-2222"}`,
			"renamed-both@test.com", "+62 822-2222"},
		{"update-field-valid-empty-email@test.com", `{"email":"","phone":"+62 833-3333"}`,
			"update-field-valid-empty-email@test.com", "+62 833-3333"},
		{"update-field-valid-empty-phone@test.com", `{"phone":"","email":"renamed-empty-phone@test.com"}`,
			"renamed-empty-phone@test.com", "+62 800-0000"},
	}
	for _, tc := range valid {
		id, url := seedWithPhone(tc.email)
		rec := doJSON(mux, http.MethodPatch, url, lifecycleAdminKey, tc.body)
		if rec.Code != http.StatusOK {
			t.Errorf("valid patch body %s: got %d, want 200 (%s)", tc.body, rec.Code, rec.Body.String())
			continue
		}
		updated, err := app.FindRecordById("tenants", id)
		if err != nil {
			t.Fatalf("reload tenant: %v", err)
		}
		if updated.GetString("email") != tc.wantEmail {
			t.Errorf("valid patch body %s: email = %q, want %q", tc.body, updated.GetString("email"), tc.wantEmail)
		}
		if updated.GetString("phone") != tc.wantPhone {
			t.Errorf("valid patch body %s: phone = %q, want %q", tc.body, updated.GetString("phone"), tc.wantPhone)
		}
	}
}
