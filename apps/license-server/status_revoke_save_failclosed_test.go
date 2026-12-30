package main

// /status revoke persistence failure: when a client sends
// revoke=true for a registered machine and the save of revoked_at
// fails, handleStatus only logged the error and fell through to
// attestation, answering 200 with device_revoked=false,
// revoke_performed=false, hardware_verified=true and a freshly
// minted hardware_token — assuring the caller (and any client
// caching the verdict) that a device it just asked to revoke is
// clear to run, token included. The Rust client does not even
// parse revoke_performed, so nothing downstream distinguishes
// "revoke refused by the database" from "not revoked". Same
// fail-open shape the machine/subscription lookups refuse with a
// 500: a failed revocation write is not a not-revoked verdict.

import (
	"encoding/json"
	"net/http"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

func TestStatus_RevokeSaveDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statusrevokef01"
	apiKey := "test-api-key-status-revoke-failclosed"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")

	machCol, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		t.Fatalf("tenant_machines collection: %v", err)
	}
	machine := core.NewRecord(machCol)
	machine.Set("id", "statrevokefail1")
	machine.Set("machine_id", "statrevokefail1")
	machine.Set("tenant_id", tenantID)
	if err := app.Save(machine); err != nil {
		t.Fatalf("save machine: %v", err)
	}

	body := `{"machine_id":"statrevokefail1","revoke":true}`

	// Faulty first (the control below performs the revocation):
	// the revoke write fails, so the handler must fail the request
	// instead of minting a hardware token for the device.
	faulty := &sliceMFaultApp{App: app, failSave: "tenant_machines"}
	e, rec := sliceMEvent(faulty, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, body)
	if err := handleStatus(faulty)(e); err != nil {
		t.Fatalf("faulty /status returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty /status = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"device_revoked":false`) {
		t.Errorf("faulty /status assured device_revoked=false: %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"hardware_token":"hwt_`) {
		t.Errorf("faulty /status minted a hardware token: %s", rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "machine revoke failed") {
		t.Errorf("faulty /status body = %s, want machine revoke failure", rec.Body.String())
	}

	// Control: a healthy revoke still performs and reports it.
	e, rec = sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, body)
	if err := handleStatus(app)(e); err != nil {
		t.Fatalf("healthy /status: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("healthy /status = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("unmarshal healthy /status: %v", err)
	}
	if resp["device_revoked"] != true || resp["revoke_performed"] != true {
		t.Fatalf("healthy /status device_revoked=%v revoke_performed=%v, want true/true",
			resp["device_revoked"], resp["revoke_performed"])
	}
}
