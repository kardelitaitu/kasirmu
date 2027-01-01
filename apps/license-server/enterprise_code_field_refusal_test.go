package main

// Enterprise-code mint field-presence refusals: every field of
// POST /api/v1/admin/enterprise-codes is optional, so an empty body,
// {} or an explicit empty custom_code deliberately mints a random
// unattributed code. But a body that DOES carry an instruction the
// decoder cannot see used to decode to the zero value and mint
// anyway: a misspelled custom_code minted a random code instead of
// the code sales agreed with the prospect, a null or whitespace-only
// email/prospect_name minted a code with the tracking attribution
// silently dropped, an unknown extra field (e.g. days) was ignored
// while the operator believed the code was constrained, and a null
// body minted a random code. Each minted code is a bearer credential
// for a 30-day Enterprise trial, so an unintended mint is a live
// entitlement nobody described. Such bodies must refuse 400 naming
// the field and mint nothing.

import (
	"net/http"
	"strings"
	"testing"
)

func TestEnterpriseCode_MisspelledOrNullFieldRefusesInsteadOfMinting(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	auth := "Bearer " + "secret-admin-key"

	cases := []struct {
		body string
		want string
	}{
		{`{"custom_cod":"ACME-2026-01"}`, "custom_cod"},
		{`{"custom_code":null}`, "custom_code"},
		{`{"custom_code":"ACME-2026-02","email":null}`, "email"},
		{`{"custom_code":"ACME-2026-03","prospect_name":null}`, "prospect_name"},
		{`{"custom_code":"ACME-2026-04","days":365}`, "days"},
		{`{"custom_code":"   "}`, "custom_code"},
		{`{"custom_code":"ACME-2026-05","email":"  "}`, "email"},
		{`{"custom_code":"DUP-CODE-01","custom_code":"DUP-CODE-02"}`, "duplicate field custom_code"},
		{`{"custom_code":"DUP-CODE-03","email":"a@example.com","email":"b@example.com"}`, "duplicate field email"},
		{`null`, "invalid JSON body"},
	}
	for _, tc := range cases {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/enterprise-codes", auth, tc.body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("mint body %s: got %d, want 400 (%s)", tc.body, rec.Code, rec.Body.String())
			continue
		}
		if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("mint body %s: refusal %s does not name %q", tc.body, rec.Body.String(), tc.want)
		}
	}
	rows, err := app.FindRecordsByFilter("enterprise_approvals", "id != ''", "", 0, 0)
	if err != nil {
		t.Fatalf("list minted codes: %v", err)
	}
	if len(rows) != 0 {
		t.Errorf("refused mints created %d codes, want 0", len(rows))
	}

	// Explicit valid spelling still mints the described code, and the
	// documented all-optional shapes still mint a random code.
	for _, body := range []string{
		`{"custom_code":"FIELD-OK-01","email":"lead@example.com","prospect_name":"Lead Co"}`,
		`{}`,
		`{"custom_code":""}`,
		"",
	} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/enterprise-codes", auth, body)
		if rec.Code != http.StatusOK {
			t.Errorf("valid mint body %q: got %d, want 200 (%s)", body, rec.Code, rec.Body.String())
		}
	}
	if row, err := app.FindFirstRecordByData("enterprise_approvals", "code", "FIELD-OK-01"); err != nil || row == nil {
		t.Errorf("explicit custom_code not minted: row=%v err=%v", row, err)
	}
}
