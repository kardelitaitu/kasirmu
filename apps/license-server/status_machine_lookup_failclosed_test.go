package main

// /status machine lookup failure: handleStatus used to treat ANY
// tenant_machines query error as "machine not registered to this
// tenant", answering 200 with device_revoked=false (and the active
// subscription) even when the reporting device had in fact been
// revoked — the same invented-verdict shape the subscription query
// below it already refuses with a 500, because clients cache the
// status verdict. A query failure is not a revocation verdict: the
// handler must fail the request instead of assuring the caller the
// device is not revoked.

import (
	"encoding/json"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

func TestStatus_MachineLookupDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "statusmachfail1"
	apiKey := "status_mach_fail_key_0001"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")

	machCol, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		t.Fatalf("tenant_machines collection: %v", err)
	}
	machine := core.NewRecord(machCol)
	machine.Set("id", "statmachfail001")
	machine.Set("machine_id", "statmachfail001")
	machine.Set("tenant_id", tenantID)
	machine.Set("revoked_at", time.Now().UTC().Add(-time.Hour))
	if err := app.Save(machine); err != nil {
		t.Fatalf("save revoked machine: %v", err)
	}

	body := `{"machine_id":"statmachfail001"}`

	// Control: a healthy lookup still reports the revocation.
	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, body)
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
	if resp["device_revoked"] != true {
		t.Fatalf("healthy /status device_revoked = %v, want true", resp["device_revoked"])
	}

	// Database error on the machine lookup: fail closed. Answering
	// 200/device_revoked=false would tell a revoked device (and any
	// client caching the verdict) that it is clear to run.
	faulty := &sliceMFaultApp{App: app, failQuery: "tenant_machines"}
	e, rec = sliceMEvent(faulty, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, body)
	if err := handleStatus(faulty)(e); err != nil {
		t.Fatalf("faulty /status returned handler error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("faulty /status = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"device_revoked":false`) {
		t.Errorf("faulty /status assured device_revoked=false: %s", rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "machine lookup failed") {
		t.Errorf("faulty /status body = %s, want machine lookup failure", rec.Body.String())
	}
}
