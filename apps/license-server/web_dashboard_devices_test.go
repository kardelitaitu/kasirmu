package main

// Slice B2: web dashboard devices + revoke isolation/format pins.
//
// Three bugs pinned Red-first here:
//  1. Cross-tenant revoke answered 403 while a missing device answered
//     404 — an existence oracle for other tenants' device ids. Sibling
//     handlers (web identities unlink, admin device revoke) answer
//     404 for both unknown and not-yours; this endpoint must match.
//  2. revoked_at was rendered with GetString, leaking PocketBase's
//     internal datetime form ("2026-03-04 05:06:07.000Z") instead of
//     RFC3339, and the idempotent repeat-revoke answer differed in
//     format from the first revoke answer for the same instant.
//  3. The revoke success log line carried the tenant's raw email
//     instead of maskEmail, unlike every sibling dashboard log line.

import (
	"bytes"
	"encoding/json"
	"log"
	"net/http"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// b2MachineByMachineID reloads a tenant_machines row by its machine_id.
func b2MachineByMachineID(t *testing.T, app *tests.TestApp, machineID string) *core.Record {
	t.Helper()
	rec, err := app.FindFirstRecordByData("tenant_machines", "machine_id", machineID)
	if err != nil || rec == nil {
		t.Fatalf("find machine %q: %v", machineID, err)
	}
	return rec
}

// b2OtherTenant seeds a second tenant the way the fixed-token caveat
// requires: seedDashboardTenant always issues the same session token, so
// a second call would silently re-point the first tenant's token at the
// second tenant. The other tenant therefore gets its own unique token
// via createTenantForEmail + seedMachine + createSession.
func b2OtherTenant(t *testing.T, app *tests.TestApp, email, token, machineID string) (tenantID, deviceID string) {
	t.Helper()
	tenant, err := createTenantForEmail(app, email)
	if err != nil {
		t.Fatalf("createTenantForEmail %q: %v", email, err)
	}
	seedMachine(t, app, machineID, tenant.Id)
	webOtpStore.createSession(hashWebToken(token), tenant.Id)
	return tenant.Id, b2MachineByMachineID(t, app, machineID).Id
}

// b2ListDevices GETs /api/v1/web/devices and returns the raw body plus
// the decoded device rows.
func b2ListDevices(t *testing.T, mux http.Handler, token string) (string, []map[string]any) {
	t.Helper()
	rec := doJSON(mux, http.MethodGet, "/api/v1/web/devices", "Bearer "+token, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("GET devices: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
	var body struct {
		Devices []map[string]any `json:"devices"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("decode devices: %v (%s)", err, rec.Body.String())
	}
	return rec.Body.String(), body.Devices
}

// b2Revoke POSTs the revoke endpoint and returns status + raw body.
func b2Revoke(mux http.Handler, token, deviceID string) (int, string) {
	auth := ""
	if token != "" {
		auth = "Bearer " + token
	}
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/devices/"+deviceID+"/revoke", auth, "")
	return rec.Code, rec.Body.String()
}

// b2RevokedAt extracts revoked_at from a revoke response body.
func b2RevokedAt(t *testing.T, raw string) string {
	t.Helper()
	var body struct {
		Status    string `json:"status"`
		RevokedAt string `json:"revoked_at"`
	}
	if err := json.Unmarshal([]byte(raw), &body); err != nil {
		t.Fatalf("decode revoke body: %v (%s)", err, raw)
	}
	if body.Status != "revoked" {
		t.Fatalf("revoke status = %q, want revoked (%s)", body.Status, raw)
	}
	return body.RevokedAt
}

func b2Raw(t *testing.T, app *tests.TestApp, query string, params map[string]any) {
	t.Helper()
	if _, err := app.DB().NewQuery(query).Bind(params).Execute(); err != nil {
		t.Fatalf("raw update %q: %v", query, err)
	}
}

// Cross-tenant list exclusion + newest-first ordering: the caller's list
// contains exactly their own devices in -created order and never the
// other tenant's device; the other tenant's list proves their device
// really exists (so exclusion is isolation, not a seeding miss).
func TestWebDashboardDevices_CrossTenantExclusionAndOrdering(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "b2-list-owner@example.com")
	seedMachine(t, app, "b2-own-old", tenantID)
	seedMachine(t, app, "b2-own-new", tenantID)
	otherToken := "b2-other-list-token-0001"
	_, otherDeviceID := b2OtherTenant(t, app, "b2-list-other@example.com", otherToken, "b2-other-secret")

	// Pin distinct created stamps so ordering is deterministic:
	// b2-own-new (Jan 3) > mach-1 (Jan 2) > b2-own-old (Jan 1).
	for machineID, created := range map[string]string{
		"b2-own-old": "2026-01-01 00:00:00.000Z",
		"mach-1":     "2026-01-02 00:00:00.000Z",
		"b2-own-new": "2026-01-03 00:00:00.000Z",
	} {
		rec := b2MachineByMachineID(t, app, machineID)
		b2Raw(t, app, "UPDATE tenant_machines SET created = {:created} WHERE id = {:id}",
			map[string]any{"created": created, "id": rec.Id})
	}

	raw, devices := b2ListDevices(t, mux, token)
	if strings.Contains(raw, "b2-other-secret") || strings.Contains(raw, otherDeviceID) {
		t.Errorf("owner list leaked other tenant device: %s", raw)
	}
	want := []string{"b2-own-new", "mach-1", "b2-own-old"}
	if len(devices) != len(want) {
		t.Fatalf("owner devices = %d, want %d (%s)", len(devices), len(want), raw)
	}
	for i, machineID := range want {
		if devices[i]["machine_id"] != machineID {
			t.Errorf("devices[%d].machine_id = %v, want %q (newest first)", i, devices[i]["machine_id"], machineID)
		}
		if devices[i]["revoked_at"] != "" {
			t.Errorf("devices[%d].revoked_at = %v, want empty for unrevoked", i, devices[i]["revoked_at"])
		}
	}

	_, otherDevices := b2ListDevices(t, mux, otherToken)
	if len(otherDevices) != 1 || otherDevices[0]["machine_id"] != "b2-other-secret" {
		t.Errorf("other tenant devices = %v, want exactly [b2-other-secret]", otherDevices)
	}
}

// Empty list shape: a tenant with no devices gets "devices":[] — an
// empty JSON array, never null — so the frontend can iterate blindly.
func TestWebDashboardDevices_EmptyListIsArrayNotNull(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenant, err := createTenantForEmail(app, "b2-empty@example.com")
	if err != nil {
		t.Fatalf("createTenantForEmail: %v", err)
	}
	token := "b2-empty-token-0001"
	webOtpStore.createSession(hashWebToken(token), tenant.Id)

	raw, devices := b2ListDevices(t, mux, token)
	if len(devices) != 0 {
		t.Fatalf("devices = %v, want empty", devices)
	}
	if !strings.Contains(raw, `"devices":[]`) {
		t.Errorf("empty devices body = %s, want \"devices\":[] shape", raw)
	}
}

// revoked_at format: exact RFC3339 everywhere it is rendered — the
// device list, the first revoke answer, and the idempotent repeat —
// all byte-identical for the same instant. GetString leaks
// PocketBase's internal "2026-03-04 05:06:07.000Z" form.
func TestWebDashboardDevices_RevokedAtIsExactRFC3339Everywhere(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "b2-format@example.com")

	// Pre-revoked device with a known instant.
	seedMachine(t, app, "b2-pre-revoked", tenantID)
	pre := b2MachineByMachineID(t, app, "b2-pre-revoked")
	const known = "2026-03-04T05:06:07Z"
	pre.Set("revoked_at", known)
	if err := app.Save(pre); err != nil {
		t.Fatalf("save pre-revoked machine: %v", err)
	}

	_, devices := b2ListDevices(t, mux, token)
	found := false
	for _, d := range devices {
		if d["machine_id"] == "b2-pre-revoked" {
			found = true
			if d["revoked_at"] != known {
				t.Errorf("list revoked_at = %v, want exact %q", d["revoked_at"], known)
			}
		}
	}
	if !found {
		t.Fatalf("pre-revoked device missing from list: %v", devices)
	}

	// Idempotent revoke of the pre-revoked device: same exact string.
	code, raw := b2Revoke(mux, token, pre.Id)
	if code != http.StatusOK {
		t.Fatalf("repeat revoke pre-revoked: got %d (%s)", code, raw)
	}
	if got := b2RevokedAt(t, raw); got != known {
		t.Errorf("idempotent revoked_at = %q, want exact %q", got, known)
	}

	// Fresh revoke: first answer, repeat answer and list entry must be
	// byte-identical RFC3339 for the stored instant.
	fresh := b2MachineByMachineID(t, app, "mach-1")
	code, raw = b2Revoke(mux, token, fresh.Id)
	if code != http.StatusOK {
		t.Fatalf("fresh revoke: got %d (%s)", code, raw)
	}
	first := b2RevokedAt(t, raw)
	if _, err := time.Parse(time.RFC3339, first); err != nil {
		t.Errorf("first revoked_at %q is not RFC3339: %v", first, err)
	}
	code, raw = b2Revoke(mux, token, fresh.Id)
	if code != http.StatusOK {
		t.Fatalf("repeat fresh revoke: got %d (%s)", code, raw)
	}
	if got := b2RevokedAt(t, raw); got != first {
		t.Errorf("repeat revoked_at = %q, want byte-identical to first %q", got, first)
	}
	if stored := formatDateField(b2MachineByMachineID(t, app, "mach-1"), "revoked_at"); stored != first {
		t.Errorf("stored revoked_at renders %q, want first answer %q", stored, first)
	}
	_, devices = b2ListDevices(t, mux, token)
	for _, d := range devices {
		if d["machine_id"] == "mach-1" && d["revoked_at"] != first {
			t.Errorf("list revoked_at = %v, want exact %q", d["revoked_at"], first)
		}
	}
}

// Cross-tenant revoke must be indistinguishable from a missing device:
// same 404, same body, and no write to the victim row. A 403 here is
// an existence oracle for other tenants' device ids.
func TestWebDashboardRevoke_CrossTenantIs404AndWritesNothing(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "b2-attacker@example.com")
	otherToken := "b2-victim-token-0001"
	_, victimDeviceID := b2OtherTenant(t, app, "b2-victim@example.com", otherToken, "b2-victim-device")

	code, crossBody := b2Revoke(mux, token, victimDeviceID)
	if code != http.StatusNotFound {
		t.Errorf("cross-tenant revoke: got %d, want 404 (%s)", code, crossBody)
	}
	missingCode, missingBody := b2Revoke(mux, token, "b2nosuchdevice01")
	if missingCode != http.StatusNotFound {
		t.Fatalf("missing-device revoke: got %d, want 404 (%s)", missingCode, missingBody)
	}
	if crossBody != missingBody {
		t.Errorf("cross-tenant body %q differs from missing body %q — existence oracle", crossBody, missingBody)
	}
	if got := formatDateField(b2MachineByMachineID(t, app, "b2-victim-device"), "revoked_at"); got != "" {
		t.Errorf("victim device revoked_at = %q after cross-tenant attempt, want empty (no write)", got)
	}

	// The victim can still revoke their own device afterwards.
	if code, raw := b2Revoke(mux, otherToken, victimDeviceID); code != http.StatusOK {
		t.Errorf("victim self-revoke after attack: got %d (%s)", code, raw)
	}
}

// Unauthenticated revoke writes nothing, and an empty device id is a
// 400 before any lookup (direct handler call: the router never routes
// an empty {id} segment to this handler).
func TestWebDashboardRevoke_UnauthAndEmptyIDWriteNothing(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "b2-unauth@example.com")
	device := b2MachineByMachineID(t, app, "mach-1")

	if rec := doJSON(mux, http.MethodGet, "/api/v1/web/devices", "", ""); rec.Code != http.StatusUnauthorized {
		t.Errorf("unauth devices list: got %d, want 401 (%s)", rec.Code, rec.Body.String())
	}
	if code, raw := b2Revoke(mux, "", device.Id); code != http.StatusUnauthorized {
		t.Errorf("unauth revoke: got %d, want 401 (%s)", code, raw)
	}
	if code, raw := b2Revoke(mux, "b2-bogus-token-0001", device.Id); code != http.StatusUnauthorized {
		t.Errorf("bogus-token revoke: got %d, want 401 (%s)", code, raw)
	}

	e, rec := sliceMEvent(app, http.MethodPost, "/api/v1/web/devices//revoke", "Bearer "+token, "")
	e.Request.SetPathValue("id", "")
	_ = handleWebRevokeDevice(app)(e)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("empty device id: got %d, want 400 (%s)", rec.Code, rec.Body.String())
	}

	if got := formatDateField(b2MachineByMachineID(t, app, "mach-1"), "revoked_at"); got != "" {
		t.Errorf("revoked_at = %q after refused revokes, want empty (no write)", got)
	}
}

// The revoke success log line must carry maskEmail, never the raw
// address (PII into log aggregation), matching sibling dashboard lines.
func TestWebDashboardRevoke_LogMasksEmail(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	const email = "b2.secret.person@example.com"
	_, token := seedDashboardTenant(t, app, email)
	device := b2MachineByMachineID(t, app, "mach-1")

	var buf bytes.Buffer
	log.SetOutput(&buf)
	t.Cleanup(func() { log.SetOutput(os.Stderr) })
	code, raw := b2Revoke(mux, token, device.Id)
	log.SetOutput(os.Stderr)
	if code != http.StatusOK {
		t.Fatalf("revoke: got %d (%s)", code, raw)
	}
	out := buf.String()
	if strings.Contains(out, email) || strings.Contains(out, "b2.secret.person") {
		t.Errorf("revoke log leaked raw email: %q", out)
	}
	if want := maskEmail(email); !strings.Contains(out, want) {
		t.Errorf("revoke log = %q, want masked email %q present", out, want)
	}
}

// Faults are 500s, never false success: a failed devices query must
// not masquerade as an empty list, and a failed revoke save must not
// report revoked (and must write nothing).
func TestWebDashboardDevices_FaultsAre500NotFalseSuccess(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	_, token := seedDashboardTenant(t, app, "b2-fault@example.com")
	device := b2MachineByMachineID(t, app, "mach-1")

	queryFault := &sliceMFaultApp{App: app, failQuery: "tenant_machines"}
	e, rec := sliceMEvent(queryFault, http.MethodGet, "/api/v1/web/devices", "Bearer "+token, "")
	_ = handleWebDevices(queryFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("devices query fault: got %d, want 500 (%s)", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"devices"`) {
		t.Errorf("devices query fault returned a devices payload: %s", rec.Body.String())
	}

	saveFault := &sliceMFaultApp{App: app, failSave: "tenant_machines"}
	e, rec = sliceMEvent(saveFault, http.MethodPost,
		"/api/v1/web/devices/"+device.Id+"/revoke", "Bearer "+token, "")
	e.Request.SetPathValue("id", device.Id)
	_ = handleWebRevokeDevice(saveFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("revoke save fault: got %d, want 500 (%s)", rec.Code, rec.Body.String())
	}
	if got := formatDateField(b2MachineByMachineID(t, app, "mach-1"), "revoked_at"); got != "" {
		t.Errorf("revoked_at = %q after failed save, want empty (no write)", got)
	}
}
