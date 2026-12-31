package main

import (
	"net/http"
	"strings"
	"testing"
)

// A whitespace-only machine_id is no machine identity at all: it used
// to pass the required-field check, mint a subscription, and then fail
// seat registration (a blank id cannot be stored), so the tenant held
// a signed payload with zero registered machines and every later
// re-activation read an empty seat count. It must refuse 400 before
// the key is consumed, exactly like a missing machine_id.
func TestActivate_WhitespaceOnlyMachineIDRefused(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "activblankmach1", "activblankkey01", "active")
	seedLicenseKey(t, app, "OZ-BLANK-MACH01", "free", "unused", "2099-12-31 23:59:59.000Z")

	rec := servePost(t, se, "/api/v1/license/activate", "Bearer activblankkey01", nil,
		"{\"key\":\"OZ-BLANK-MACH01\",\"email\":\"activblankmach1@example.com\",\"machine_id\":\"   \"}")
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("whitespace-only machine_id: expected 400, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Error("a refused activation must not return a signed payload")
	}
	key, _ := app.FindFirstRecordByData("license_keys", "key", "OZ-BLANK-MACH01")
	if key.GetString("status") != "unused" {
		t.Errorf("a refused activation must not consume the key, status = %q", key.GetString("status"))
	}
	if subs, _ := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 0, 0,
		map[string]any{"tid": "activblankmach1"}); len(subs) != 0 {
		t.Errorf("a refused activation must not mint a subscription, got %d", len(subs))
	}
	if machines, _ := app.FindRecordsByFilter("tenant_machines", "tenant_id = {:tid}", "", 0, 0,
		map[string]any{"tid": "activblankmach1"}); len(machines) != 0 {
		t.Errorf("a refused activation must not register a machine, got %d", len(machines))
	}
}

// A padded machine_id names the same machine as its trimmed form
// (pairing/start already trims): activation must register the seat
// under the trimmed id, not under a padded id that cannot be stored
// and so never occupies a seat.
func TestActivate_PaddedMachineIDRegistersTrimmedSeat(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "activpadmach001", "activpadkey0001", "active")
	seedLicenseKey(t, app, "OZ-PAD-MACH0001", "free", "unused", "2099-12-31 23:59:59.000Z")

	rec := servePost(t, se, "/api/v1/license/activate", "Bearer activpadkey0001", nil,
		"{\"key\":\"OZ-PAD-MACH0001\",\"email\":\"activpadmach001@example.com\",\"machine_id\":\"  aaaaaaaaaaaaaaa  \"}")
	if rec.Code != http.StatusOK {
		t.Fatalf("padded machine_id activation: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	machine, err := app.FindRecordById("tenant_machines", "aaaaaaaaaaaaaaa")
	if err != nil {
		t.Fatalf("seat must be registered under the trimmed machine_id: %v", err)
	}
	if machine.GetString("tenant_id") != "activpadmach001" {
		t.Errorf("registered machine tenant = %q, want activpadmach001", machine.GetString("tenant_id"))
	}
}
