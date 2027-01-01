package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

func assertStatusVerified(t *testing.T, resp map[string]any, label string) {
	t.Helper()
	if resp["hardware_verified"] != true || resp["device_revoked"] != false {
		t.Errorf("%s: verified=%v revoked=%v, want true/false", label, resp["hardware_verified"], resp["device_revoked"])
	}
}

func storedHardwareFingerprint(t *testing.T, app *tests.TestApp, machineID string) string {
	t.Helper()
	stored, err := app.FindRecordById("tenant_machines", machineID)
	if err != nil {
		t.Fatalf("find machine: %v", err)
	}
	return stored.GetString("hardware_fingerprint")
}

func seedStoredHardwareFingerprint(t *testing.T, app *tests.TestApp, machineID, fingerprint string) {
	t.Helper()
	stored, err := app.FindRecordById("tenant_machines", machineID)
	if err != nil {
		t.Fatalf("find machine: %v", err)
	}
	stored.Set("hardware_fingerprint", fingerprint)
	if err := app.Save(stored); err != nil {
		t.Fatalf("seed padded stored fingerprint: %v", err)
	}
}

// The hardware fingerprint is an identity the status endpoint binds on
// first report and compares verbatim afterwards. A padded first report
// must bind the trimmed identity (mirroring machine_id in the same
// handler): binding it verbatim makes the next, correctly spelled
// report a "mismatch" that answers device_revoked=true for the
// legitimate device. A whitespace-only report is no identity at all
// and must not bind, or it poisons the seat the same way.
func TestStatusHardware_PaddedFingerprintBindsTrimmedIdentity(t *testing.T) {
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "hwtenantpad0001"
	apiKey := "hw_apikey_pad000000001"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")

	machCol, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		t.Fatalf("tenant_machines collection: %v", err)
	}
	machine := core.NewRecord(machCol)
	machine.Set("id", "machpad00000001")
	machine.Set("machine_id", "machpad00000001")
	machine.Set("tenant_id", tenantID)
	machine.Set("first_seen_at", time.Now().UTC().Add(-24*time.Hour))
	if err := app.Save(machine); err != nil {
		t.Fatalf("save machine: %v", err)
	}

	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux: %v", err)
	}
	post := func(body string) map[string]any {
		t.Helper()
		req := httptest.NewRequest(http.MethodPost, "/api/v1/license/status", strings.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+apiKey)
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			t.Fatalf("status %d: %s", rec.Code, rec.Body.String())
		}
		var resp map[string]any
		if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
			t.Fatalf("unmarshal: %v", err)
		}
		return resp
	}

	hwFP := "hw_1111222233334444555566667777888899990000aaaabbbbccccddddeeeeffff"

	// Whitespace-only report binds nothing.
	post(`{"machine_id":"machpad00000001","hardware_fingerprint":"   "}`)
	if got := storedHardwareFingerprint(t, app, machine.Id); got != "" {
		t.Errorf("whitespace-only fingerprint bound %q, want no binding", got)
	}

	// Padded report binds the trimmed identity.
	resp := post(`{"machine_id":"machpad00000001","hardware_fingerprint":"  ` + hwFP + `  "}`)
	assertStatusVerified(t, resp, "padded report")
	if got := storedHardwareFingerprint(t, app, machine.Id); got != hwFP {
		t.Errorf("stored fingerprint %q, want trimmed %q", got, hwFP)
	}

	// The correctly spelled report afterwards is the same device,
	// not a cloned-machine mismatch.
	resp = post(`{"machine_id":"machpad00000001","hardware_fingerprint":"` + hwFP + `"}`)
	assertStatusVerified(t, resp, "unpadded report after padded bind")

	// A seat bound padded before canonicalization heals: the stored
	// side is trimmed for comparison, so it does not mismatch forever.
	seedStoredHardwareFingerprint(t, app, machine.Id, "  "+hwFP+"  ")
	resp = post(`{"machine_id":"machpad00000001","hardware_fingerprint":"` + hwFP + `"}`)
	assertStatusVerified(t, resp, "unpadded report against legacy padded binding")
}
