package main

// /status machine identity canonicalization: activate and pairing/start
// trim machine_id, so the seat is stored under the trimmed id. /status
// did not trim, so a padded machine_id missed the seat lookup entirely:
// a revoked device was answered device_revoked=false (the verdict
// clients cache), and revoke:true with a padded id silently revoked
// nothing while answering 200. Padding must name the same machine.

import (
	"encoding/json"
	"net/http"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

func seedStatusMachine(t *testing.T, app core.App, tenantID, machineID string, revoked bool) {
	t.Helper()
	machCol, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		t.Fatalf("tenant_machines collection: %v", err)
	}
	machine := core.NewRecord(machCol)
	machine.Set("id", machineID)
	machine.Set("machine_id", machineID)
	machine.Set("tenant_id", tenantID)
	if revoked {
		machine.Set("revoked_at", time.Now().UTC().Add(-time.Hour))
	}
	if err := app.Save(machine); err != nil {
		t.Fatalf("save machine: %v", err)
	}
}

func TestStatus_PaddedMachineIDStillReportsRevokedDevice(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statuspadmach01"
	apiKey := "test-api-key-status-padded-machine"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedStatusMachine(t, app, tenantID, "statpadmach0001", true)

	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey,
		`{"machine_id":"  statpadmach0001  "}`)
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
		t.Errorf("padded machine_id device_revoked = %v, want true: %s", resp["device_revoked"], rec.Body.String())
	}
}

func TestStatus_PaddedMachineIDRevokeIsPerformed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statuspadrev001"
	apiKey := "test-api-key-status-padded-revoke"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedStatusMachine(t, app, tenantID, "statpadrev00001", false)

	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey,
		`{"machine_id":"  statpadrev00001  ","revoke":true}`)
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
		t.Errorf("padded revoke device_revoked=%v revoke_performed=%v, want true/true: %s",
			resp["device_revoked"], resp["revoke_performed"], rec.Body.String())
	}
	machine, err := app.FindRecordById("tenant_machines", "statpadrev00001")
	if err != nil {
		t.Fatalf("reload machine: %v", err)
	}
	if machine.GetDateTime("revoked_at").IsZero() {
		t.Error("padded revoke must persist revoked_at on the trimmed machine")
	}
}
