package main

// Robustness tests for the admin add-on endpoints
// (/api/v1/admin/license-addons) — bug hunt round 10.
//
// B44: addon_id had no length cap and the addons array had no size
//      check, while the license_keys.addons column is Max:1024. A single
//      oversized addon_id — or enough small ones — therefore reached
//      Save and failed PocketBase's field validation, surfacing a 500
//      for plainly bad admin input (same class as B42's enterprise
//      fields and B30's unknown tier_key).

import (
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"testing"
)

func TestAddonB44_OversizedAddonIDIsBadRequestNot500(t *testing.T) {
	app, mux := dashboardMux(t)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	seedLicenseKeyWithAddons(t, app, "OZ-B44-LONG-01", "plus", "[]")

	body := `{"license_key":"OZ-B44-LONG-01","addon_id":"` + strings.Repeat("x", 1200) + `"}`
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/license-addons",
		"Bearer secret-admin-key", body)
	if rec.Code == http.StatusInternalServerError {
		t.Fatalf("got 500 (validation leak), want 400; body=%s", rec.Body.String())
	}
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("got %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
}

func TestAddonB44_AddonListOverflowIsBadRequestNot500(t *testing.T) {
	app, mux := dashboardMux(t)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	// Seed a record just UNDER the 1024-rune cap so that appending one
	// more addon crosses it — the request itself is well-formed (a
	// 13-char id passes any sane per-id cap), only the resulting column
	// value is too big. 56 ids = 1009 chars; +1 comma +15 quoted = 1025.
	var ids []string
	for i := 0; i < 56; i++ {
		ids = append(ids, fmt.Sprintf("addon_number_%02d", i))
	}
	seedJSON, err := json.Marshal(ids)
	if err != nil {
		t.Fatalf("marshal seed addons: %v", err)
	}
	if len(seedJSON) >= 1024 {
		t.Fatalf("seed array must be valid on its own, got %d chars", len(seedJSON))
	}
	seedLicenseKeyWithAddons(t, app, "OZ-B44-OVER-01", "plus", string(seedJSON))

	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/license-addons",
		"Bearer secret-admin-key",
		`{"license_key":"OZ-B44-OVER-01","addon_id":"extra_addon_x"}`)
	if rec.Code == http.StatusInternalServerError {
		t.Fatalf("got 500 (validation leak), want 400; body=%s", rec.Body.String())
	}
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("got %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
}

// Guard: the normal path must keep working after the caps are added.
func TestAddonB44_NormalAddonPurchaseStillSucceeds(t *testing.T) {
	app, mux := dashboardMux(t)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	seedLicenseKeyWithAddons(t, app, "OZ-B44-OK-0001", "plus", `["priority_support"]`)

	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/license-addons",
		"Bearer secret-admin-key",
		`{"license_key":"OZ-B44-OK-0001","addon_id":"advanced_analytics"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("got %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
}

// Parser bound: admin JSON bodies cap at 64 KiB like the public handlers,
// so an authenticated-but-hostile admin client cannot make the server
// buffer an unbounded body. 128 KiB sits above the admin cap and below
// any router-level cap, isolating the per-handler bound.
func TestAddonAdmin_OversizedBodyIsBadRequest(t *testing.T) {
	_, mux := dashboardMux(t)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	body := `{"license_key":"OZ-NOSUCH-01","addon_id":"advanced_analytics","pad":"` +
		strings.Repeat("x", 128*1024) + `"}`
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/license-addons",
		"Bearer secret-admin-key", body)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("got %d, want 400 (body cap); body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid JSON body") {
		t.Fatalf("want invalid JSON body refusal, got %s", rec.Body.String())
	}
}

// TestAddLicenseAddon_RefusesDeadKeys: the add handler had no
// key-status gate, so adding an add-on to a revoked or expired key
// reported success (200 addon_added) while addons never reach a
// signed payload -- silent non-delivery of a paid add-on. Dead keys
// must refuse 409 and write nothing; live keys (unused pre-activation
// or activated) must still accept. A revoked_at stamp refuses even
// when the status spelling still reads activated (the CRL keys off
// revoked_at, so that row is revoked in effect).
func TestAddLicenseAddon_RefusesDeadKeys(t *testing.T) {
	for _, tc := range []struct {
		name      string
		status    string
		revokedAt string
		want      int
	}{
		{"revoked", "revoked", "", http.StatusConflict},
		{"expired", "expired", "", http.StatusConflict},
		{"activated_but_revoked_at", "activated", "2026-01-01T00:00:00Z", http.StatusConflict},
		{"unused", "unused", "", http.StatusOK},
		{"activated", "activated", "", http.StatusOK},
	} {
		t.Run(tc.name, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
			key := "OZ-ADDON-DEAD-" + tc.name
			seedLicenseKeyWithAddons(t, app, key, "plus", "[]")
			rec, err := app.FindFirstRecordByData("license_keys", "key", key)
			if err != nil {
				t.Fatalf("find seeded key: %v", err)
			}
			rec.Set("status", tc.status)
			if tc.revokedAt != "" {
				rec.Set("revoked_at", tc.revokedAt)
			}
			if err := app.Save(rec); err != nil {
				t.Fatalf("save %s key: %v", tc.name, err)
			}

			resp := doJSON(mux, http.MethodPost, "/api/v1/admin/license-addons",
				"Bearer secret-admin-key",
				fmt.Sprintf(`{"license_key":%q,"addon_id":"advanced_analytics"}`, key))
			if resp.Code != tc.want {
				t.Fatalf("add addon on %s key: got %d, want %d; body=%s",
					tc.name, resp.Code, tc.want, resp.Body.String())
			}
			after, err := app.FindFirstRecordByData("license_keys", "key", key)
			if err != nil {
				t.Fatalf("re-find key: %v", err)
			}
			addons := parseAddonsFromRecord(after)
			if tc.want == http.StatusConflict && len(addons) != 0 {
				t.Errorf("%s key: addons = %v, want nothing written on refusal", tc.name, addons)
			}
			if tc.want == http.StatusOK && (len(addons) != 1 || addons[0] != "advanced_analytics") {
				t.Errorf("%s key: addons = %v, want [advanced_analytics]", tc.name, addons)
			}
		})
	}
}

// Strict-field refusals: license_key and addon_id are both required,
// but a body carrying an instruction the decoder cannot see used to
// mutate anyway: an unknown extra field (e.g. duration_months) was
// ignored while the operator believed it constrained the add-on, a
// case-variant key matched only by encoding/json's case-insensitive
// fallback, null fields decoded to "" and refused only by accident of
// the required check without naming the null, wrong-typed fields
// refused as generic invalid JSON, a null body decoded to the zero
// request, and a second trailing JSON object was never read. Such
// bodies must refuse 400, name the field, and write nothing on both
// the add and remove paths. Mirrors the admin set-region /
// grant-subscription field refusals. Trimming and lower-casing of
// addon_id stay legitimate (pinned by the case-insensitivity tests in
// addon_admin_test.go); only the body shape is strict.
func TestAddonAdmin_UnknownOrNullFieldRefusesInsteadOfMutating(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	cases := []struct {
		method string
		seed   string
		body   string // %q is the seeded license key
		want   string
	}{
		{http.MethodPost, "[]", `{"license_key":%q,"addon_id":"advanced_analytics","duration_months":12}`, "duration_months"},
		{http.MethodPost, "[]", `{"license_key":%q,"addon_id":"advanced_analytics","addonId":"priority_support"}`, "addonId"},
		{http.MethodPost, "[]", `{"License_Key":%q,"addon_id":"advanced_analytics"}`, "License_Key"},
		{http.MethodPost, "[]", `{"license_key":%q,"Addon_Id":"advanced_analytics"}`, "Addon_Id"},
		{http.MethodPost, "[]", `{"license_key":null,"addon_id":"advanced_analytics"}`, "license_key must not be null"},
		{http.MethodPost, "[]", `{"license_key":%q,"addon_id":null}`, "addon_id must not be null"},
		{http.MethodPost, "[]", `{"license_key":%q,"addon_id":123}`, "addon_id must be a string"},
		{http.MethodPost, "[]", `{"license_key":true,"addon_id":"advanced_analytics"}`, "license_key must be a string"},
		{http.MethodPost, "[]", `{"license_key":%q,"addon_id":"advanced_analytics"} {"addon_id":"priority_support"}`, "invalid JSON body"},
		{http.MethodPost, "[]", `{"license_key":%q,"addon_id":"advanced_analytics"} garbage`, "invalid JSON body"},
		{http.MethodPost, "[]", `null`, "invalid JSON body"},
		{http.MethodPost, "[]", ``, "invalid JSON body"},
		{http.MethodPost, "[]", `{"license_key":%q,"addon_id":"advanced_analytics","addon_id":"priority_support"}`, "duplicate field addon_id"},
		{http.MethodDelete, `["advanced_analytics"]`, `{"license_key":%q,"addon_id":"priority_support","addon_id":"advanced_analytics"}`, "duplicate field addon_id"},
		{http.MethodDelete, `["advanced_analytics"]`, `{"license_key":%q,"addon_id":"advanced_analytics","duration_months":12}`, "duration_months"},
		{http.MethodDelete, `["advanced_analytics"]`, `{"license_key":%q,"Addon_Id":"advanced_analytics"}`, "Addon_Id"},
		{http.MethodDelete, `["advanced_analytics"]`, `{"license_key":%q,"addon_id":null}`, "addon_id must not be null"},
		{http.MethodDelete, `["advanced_analytics"]`, `{"license_key":%q,"addon_id":123}`, "addon_id must be a string"},
		{http.MethodDelete, `["advanced_analytics"]`, `{"license_key":%q,"addon_id":"advanced_analytics"} {"addon_id":"priority_support"}`, "invalid JSON body"},
		{http.MethodDelete, `["advanced_analytics"]`, `null`, "invalid JSON body"},
	}
	for i, tc := range cases {
		// Fresh key per case so a wrongly-applied mutation is
		// visible and cannot mask later cases.
		key := fmt.Sprintf("OZ-ADDON-STRICT-%02d", i)
		seedLicenseKeyWithAddons(t, app, key, "plus", tc.seed)
		body := tc.body
		if strings.Contains(body, "%q") {
			body = fmt.Sprintf(body, key)
		}
		rec := doJSON(mux, tc.method, "/api/v1/admin/license-addons",
			"Bearer secret-admin-key", body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s body %s: got %d, want 400 (%s)", tc.method, body, rec.Code, rec.Body.String())
		} else if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("%s body %s: refusal %s does not name %q", tc.method, body, rec.Body.String(), tc.want)
		}
		after, err := app.FindFirstRecordByData("license_keys", "key", key)
		if err != nil {
			t.Fatalf("re-find key %s: %v", key, err)
		}
		addons := parseAddonsFromRecord(after)
		wantLen := 0
		if tc.method == http.MethodDelete {
			wantLen = 1
		}
		if len(addons) != wantLen {
			t.Errorf("%s body %s: addons = %v, want %d entries (nothing written on refusal)", tc.method, body, addons, wantLen)
		}
	}

	// The exact valid spelling still adds and removes.
	seedLicenseKeyWithAddons(t, app, "OZ-ADDON-STRICT-OK", "plus", "[]")
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/license-addons",
		"Bearer secret-admin-key",
		`{"license_key":"OZ-ADDON-STRICT-OK","addon_id":"advanced_analytics"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("valid add body: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodDelete, "/api/v1/admin/license-addons",
		"Bearer secret-admin-key",
		`{"license_key":"OZ-ADDON-STRICT-OK","addon_id":"advanced_analytics"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("valid remove body: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
}
