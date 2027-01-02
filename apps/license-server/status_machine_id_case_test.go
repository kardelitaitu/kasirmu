package main

// /status machine identity canonicalization, case twin of the padded
// slice: activate folds machine_id with canonicalMachineID (trim +
// lowercase, activate_machine_id_shape_test.go pins the uppercase
// spelling naming the same seat) and trial folds the hardware
// fingerprint with normalizeHardwareFingerprint (trim + lowercase), so
// seats and bindings are stored lowercase. /status only trimmed, so an
// uppercase machine_id missed the seat lookup entirely: a revoked
// device was answered device_revoked=false (the verdict clients
// cache) and revoke:true silently revoked nothing while answering
// 200. An uppercase hardware fingerprint bound verbatim, so the next
// correctly spelled report read as a cloned-machine mismatch and
// answered device_revoked=true for the legitimate device. Case must
// name the same machine.

import (
	"encoding/json"
	"net/http"
	"testing"
)

func TestStatus_UppercaseMachineIDStillReportsRevokedDevice(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statuscasemac01"
	apiKey := "oz_status_case_mac_key_0001"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedStatusMachine(t, app, tenantID, "abcdef012345678", true)

	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey,
		`{"machine_id":"ABCDEF012345678"}`)
	if err := handleStatus(app)(e); err != nil {
		t.Fatalf("/status: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("/status = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("unmarshal /status: %v", err)
	}
	if resp["device_revoked"] != true {
		t.Errorf("uppercase machine_id device_revoked = %v, want true: %s", resp["device_revoked"], rec.Body.String())
	}
}

func TestStatus_UppercaseMachineIDRevokeIsPerformed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statuscaserev01"
	apiKey := "oz_status_case_rev_key_0001"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedStatusMachine(t, app, tenantID, "abcdef012345679", false)

	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey,
		`{"machine_id":"ABCDEF012345679","revoke":true}`)
	if err := handleStatus(app)(e); err != nil {
		t.Fatalf("/status: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("/status = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("unmarshal /status: %v", err)
	}
	if resp["device_revoked"] != true || resp["revoke_performed"] != true {
		t.Errorf("uppercase revoke device_revoked=%v revoke_performed=%v, want true/true: %s",
			resp["device_revoked"], resp["revoke_performed"], rec.Body.String())
	}
	machine, err := app.FindRecordById("tenant_machines", "abcdef012345679")
	if err != nil {
		t.Fatalf("reload machine: %v", err)
	}
	if machine.GetDateTime("revoked_at").IsZero() {
		t.Error("uppercase revoke must persist revoked_at on the canonical machine")
	}
}

func TestStatus_UppercaseHardwareFingerprintBindsCanonicalIdentity(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statuscasehw001"
	apiKey := "oz_status_case_hw_key_00001"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedStatusMachine(t, app, tenantID, "abcdef01234567a", false)

	upper := "HW_AAAABBBBCCCCDDDDEEEEFFFF0000111122223333444455556666777788889999"
	lower := "hw_aaaabbbbccccddddeeeeffff0000111122223333444455556666777788889999"

	post := func(fp string) map[string]any {
		t.Helper()
		e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey,
			`{"machine_id":"abcdef01234567a","hardware_fingerprint":"`+fp+`"}`)
		if err := handleStatus(app)(e); err != nil {
			t.Fatalf("/status: %v", err)
		}
		if rec.Code != http.StatusOK {
			t.Fatalf("/status = %d, want 200: %s", rec.Code, rec.Body.String())
		}
		var resp map[string]any
		if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
			t.Fatalf("unmarshal /status: %v", err)
		}
		return resp
	}

	if resp := post(upper); resp["hardware_verified"] != true || resp["device_revoked"] != false {
		t.Errorf("uppercase fingerprint first report: verified=%v revoked=%v, want true/false",
			resp["hardware_verified"], resp["device_revoked"])
	}
	machine, err := app.FindRecordById("tenant_machines", "abcdef01234567a")
	if err != nil {
		t.Fatalf("reload machine: %v", err)
	}
	if got := machine.GetString("hardware_fingerprint"); got != lower {
		t.Errorf("bound hardware_fingerprint = %q, want canonical %q", got, lower)
	}
	if resp := post(lower); resp["hardware_verified"] != true || resp["device_revoked"] != false {
		t.Errorf("canonical fingerprint after uppercase bind: verified=%v revoked=%v, want true/false",
			resp["hardware_verified"], resp["device_revoked"])
	}
}
