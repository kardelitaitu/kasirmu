package main

import (
	"net/http"
	"strings"
	"testing"
)

// The /status body is optional (empty means a plain status poll), but a
// body that IS sent carries side-effecting intent — revoke, hardware
// fingerprint binding, build-fingerprint reporting. A malformed,
// wrong-typed, oversized, or trailing-data body must be refused with
// 400, not silently dropped while the handler answers 200 with
// device_revoked=false / hardware_verified=true: that false assurance
// tells the caller a revocation or attestation was processed when the
// server never read it. Mirrors the admin-renew / enterprise-code
// optional-body refusals.
func TestStatus_MalformedBodyRefusedNotSilentlyIgnored(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	const tenantID = "statbodytenant1" // 15 chars (PocketBase implicit id field)
	const apiKey = "stat-body-key-01"
	const machineID = "aaaa00000000077"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedMachine(t, app, machineID, tenantID)

	refusals := []struct {
		name string
		body string
	}{
		{"truncated revoke object", `{"machine_id":"` + machineID + `","revoke":true`},
		{"revoke wrong type", `{"machine_id":"` + machineID + `","revoke":"true"}`},
		{"machine_id wrong type", `{"machine_id":123,"revoke":true}`},
		{"trailing second value", `{"machine_id":"` + machineID + `","revoke":true} {"revoke":false}`},
		{"trailing garbage", `{"machine_id":"` + machineID + `","revoke":true} garbage`},
		{"non-object body", `["` + machineID + `"]`},
		{"oversized body", `{"machine_id":"` + machineID + `","revoke":true,"pad":"` + strings.Repeat("x", 70*1024) + `"}`},
	}
	for _, tc := range refusals {
		t.Run(tc.name, func(t *testing.T) {
			rec := doJSON(mux, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, tc.body)
			if rec.Code != http.StatusBadRequest {
				t.Fatalf("got %d, want 400 refusal: %s", rec.Code, rec.Body.String())
			}
			if !strings.Contains(rec.Body.String(), "invalid JSON body") {
				t.Errorf("body = %s, want invalid JSON body error", rec.Body.String())
			}
			if strings.Contains(rec.Body.String(), "hardware_verified") {
				t.Errorf("refusal must not carry a hardware verdict: %s", rec.Body.String())
			}
		})
	}

	// None of the refused bodies may have revoked the machine — the
	// trailing-data case in particular decodes a valid revoke object
	// first, so refusal must happen before any side effect.
	machine, err := app.FindFirstRecordByData("tenant_machines", "machine_id", machineID)
	if err != nil {
		t.Fatalf("machine lookup: %v", err)
	}
	if !machine.GetDateTime("revoked_at").IsZero() {
		t.Error("machine revoked by a refused body")
	}

	// Controls: the body stays optional, and unknown fields stay
	// tolerated for forward compatibility with newer clients.
	for _, tc := range []struct{ name, body string }{
		{"empty body", ""},
		{"whitespace body", "  \n"},
		{"empty object", `{}`},
		{"unknown field", `{"future_field":1}`},
	} {
		t.Run("control_"+tc.name, func(t *testing.T) {
			rec := doJSON(mux, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, tc.body)
			if rec.Code != http.StatusOK {
				t.Fatalf("got %d, want 200: %s", rec.Code, rec.Body.String())
			}
		})
	}
}
