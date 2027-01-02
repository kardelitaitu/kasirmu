package main

import (
	"fmt"
	"net/http"
	"strings"
	"testing"
)

// A machine_id that cannot be stored as the tenant_machines record id
// (exactly 15 chars, ^[a-z0-9]+$ in pb_schema.json) used to pass the
// required-field check, mint a signed payload, and then fail seat
// registration non-fatally — so the tenant held a licence with zero
// registered machines, the seat limit never saw the installation, and
// repeating activation with fresh garbage ids seated nothing while
// minting every time. The desktop/mobile producer only ever mints the
// 15-char lowercase-hex form (kasirmu-security generate_machine_id),
// and legacy ids that ever registered are 15-char lowercase
// alphanumeric, so any other shape is no producer's identity and must
// refuse 400 before the key is consumed, like a blank machine_id.
func TestActivate_UnregistrableMachineIDRefused(t *testing.T) {
	shapes := []string{
		"mach-1",                 // short, hyphenated
		"aaaaaaaaaaaaaaa1",       // 16 chars: one past the record-id length
		"aaaaaaaaaaaaaa!",        // 15 chars but outside [a-z0-9]
		"aaaaaaaaaaaaa\\ta",      // embedded control character
		"aaaaaaaaaaaaaaé",        // non-ASCII
		strings.Repeat("a", 200), // oversized
	}
	for i, shape := range shapes {
		resetRateLimiters()
		app, se := setupDirectApp(t)
		tenantID := fmt.Sprintf("activshape%05d", i)
		key := fmt.Sprintf("OZ-SHAPE-MACH%02d", i)
		seedTenant(t, app, tenantID, fmt.Sprintf("activshapekey%02d", i), "active")
		seedLicenseKey(t, app, key, "free", "unused", "2099-12-31 23:59:59.000Z")

		body := fmt.Sprintf(
			`{"key":%q,"email":%q,"machine_id":%q}`,
			key, tenantID+"@example.com", shape,
		)
		// The control-character case is spelled with a JSON escape in
		// the table above; %q would double-escape it, so send it raw.
		if strings.Contains(shape, `\t`) {
			body = fmt.Sprintf(
				`{"key":%q,"email":%q,"machine_id":"aaaaaaaaaaaaa\ta"}`,
				key, tenantID+"@example.com",
			)
		}
		rec := servePost(t, se, "/api/v1/license/activate", fmt.Sprintf("Bearer activshapekey%02d", i), nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("machine_id %q: expected 400, got %d: %s", shape, rec.Code, rec.Body.String())
		}
		if strings.Contains(rec.Body.String(), "signed_payload") {
			t.Errorf("machine_id %q: a refused activation must not return a signed payload", shape)
		}
		keyRec, _ := app.FindFirstRecordByData("license_keys", "key", key)
		if keyRec.GetString("status") != "unused" {
			t.Errorf("machine_id %q: a refused activation must not consume the key, status = %q",
				shape, keyRec.GetString("status"))
		}
		if subs, _ := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 0, 0,
			map[string]any{"tid": tenantID}); len(subs) != 0 {
			t.Errorf("machine_id %q: a refused activation must not mint a subscription, got %d", shape, len(subs))
		}
		if machines, _ := app.FindRecordsByFilter("tenant_machines", "tenant_id = {:tid}", "", 0, 0,
			map[string]any{"tid": tenantID}); len(machines) != 0 {
			t.Errorf("machine_id %q: a refused activation must not register a machine, got %d", shape, len(machines))
		}
		app.Cleanup()
	}
}

// An uppercase spelling of the producer's 15-char hex id names the
// same machine as its lowercase form (the trial lock and the
// machine_id field already canonicalize to lowercase): activation
// must register the seat under the lowercase id, not mint a payload
// whose seat save fails on the record-id pattern.
func TestActivate_UppercaseMachineIDRegistersLowercaseSeat(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "activuppermach1", "activupperkey01", "active")
	seedLicenseKey(t, app, "OZ-UPPER-MACH01", "free", "unused", "2099-12-31 23:59:59.000Z")

	rec := servePost(t, se, "/api/v1/license/activate", "Bearer activupperkey01", nil,
		`{"key":"OZ-UPPER-MACH01","email":"activuppermach1@example.com","machine_id":"ABCDEF012345678"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("uppercase machine_id activation: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	machine, err := app.FindRecordById("tenant_machines", "abcdef012345678")
	if err != nil {
		t.Fatalf("seat must be registered under the lowercase machine_id: %v", err)
	}
	if machine.GetString("tenant_id") != "activuppermach1" {
		t.Errorf("registered machine tenant = %q, want activuppermach1", machine.GetString("tenant_id"))
	}
	if got := machine.GetString("machine_id"); got != "abcdef012345678" {
		t.Errorf("machine_id field = %q, want abcdef012345678", got)
	}
}
