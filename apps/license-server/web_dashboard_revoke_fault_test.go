package main

// Slice B3: web_dashboard revoke fault + concurrency pins.
//
// The revoke handler had two unproven paths and two real defects:
//   - empty device id (400) and save failure (500) were uncovered;
//   - a FindRecordById database failure was reported as 404 "device not
//     found", so an outage masqueraded as a missing device (the addon
//     handlers already distinguish sql.ErrNoRows from other errors);
//   - concurrent double-revoke had no lock around load-check-save, so both
//     callers could observe "not revoked", both write, and — across a
//     second boundary — return different revoked_at values for one device.
// The repeat-revoke pin also guards the sibling slice's formatDateField
// fix: the idempotent answer must byte-match the first revoke's RFC3339
// timestamp, not PocketBase's internal date form.

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"sync"
	"testing"
	"time"

	"github.com/pocketbase/dbx"
	"github.com/pocketbase/pocketbase/core"
)

// b3RevokeApp is the local fault/barrier wrapper for the seams
// sliceQFaultApp does not cover: FindRecordById on tenant_machines
// (resolveWebSession's tenants lookup must keep delegating) and a
// load barrier that forces two concurrent revokes to overlap.
type b3RevokeApp struct {
	core.App

	// findMachineErr, when non-nil, is returned for every
	// tenant_machines FindRecordById instead of delegating.
	findMachineErr error

	// barrier makes the first tenant_machines load wait until a second
	// load arrives (or a timeout, which is the serialized outcome once
	// the handler holds the tenant lock across load-check-save), so the
	// overlap is deterministic rather than scheduler-dependent.
	barrier     bool
	mu          sync.Mutex
	loads       int
	loadRelease chan struct{}
	saveCount   int
}

func (a *b3RevokeApp) FindRecordById(
	collectionModelOrIdentifier any,
	recordID string,
	optFilters ...func(q *dbx.SelectQuery) error,
) (*core.Record, error) {
	if sliceQCollectionName(collectionModelOrIdentifier) != "tenant_machines" {
		return a.App.FindRecordById(collectionModelOrIdentifier, recordID, optFilters...)
	}
	if a.findMachineErr != nil {
		return nil, a.findMachineErr
	}
	record, err := a.App.FindRecordById(collectionModelOrIdentifier, recordID, optFilters...)
	if err != nil || !a.barrier {
		return record, err
	}
	a.mu.Lock()
	a.loads++
	n := a.loads
	if n == 2 {
		close(a.loadRelease)
	}
	a.mu.Unlock()
	if n == 1 {
		select {
		case <-a.loadRelease:
		case <-time.After(400 * time.Millisecond):
		}
	}
	return record, nil
}

func (a *b3RevokeApp) Save(model core.Model) error {
	if sliceQCollectionName(model) == "tenant_machines" {
		a.mu.Lock()
		a.saveCount++
		a.mu.Unlock()
	}
	return a.App.Save(model)
}

func (a *b3RevokeApp) saves() int {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.saveCount
}

// b3RevokeDeviceID returns the seeded machine's record id for a tenant.
func b3RevokeDeviceID(t *testing.T, app core.App, tenantID string) string {
	t.Helper()
	machines, err := app.FindRecordsByFilter("tenant_machines",
		"tenant_id = {:tid}", "-created", 0, 0, map[string]any{"tid": tenantID})
	if err != nil || len(machines) != 1 {
		t.Fatalf("seeded machines = %d, err = %v; want exactly 1", len(machines), err)
	}
	return machines[0].Id
}

// b3RevokeCall invokes the handler directly so path values and fault
// wrappers the mux cannot express can be driven.
func b3RevokeCall(app core.App, token, deviceID string) *httptest.ResponseRecorder {
	e, rec := sliceQEvent(app, http.MethodPost,
		"/api/v1/web/devices/"+deviceID+"/revoke", "Bearer "+token, nil)
	e.Request.SetPathValue("id", deviceID)
	_ = handleWebRevokeDevice(app)(e)
	return rec
}

func b3RevokeBody(t *testing.T, rec *httptest.ResponseRecorder) map[string]any {
	t.Helper()
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("response is not JSON (%v): %s", err, rec.Body.String())
	}
	return body
}

func b3StoredRevokedAt(t *testing.T, app core.App, deviceID string) string {
	t.Helper()
	machine, err := app.FindRecordById("tenant_machines", deviceID)
	if err != nil {
		t.Fatalf("reload machine: %v", err)
	}
	return formatDateField(machine, "revoked_at")
}

func TestWebDashboardRevokeB3_EmptyDeviceIDIs400(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "revoke-b3-empty@test.com")
	deviceID := b3RevokeDeviceID(t, app, tenantID)

	rec := b3RevokeCall(app, token, "")
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("empty device id: got %d, want 400 (%s)", rec.Code, rec.Body.String())
	}
	if got := b3RevokeBody(t, rec)["error"]; got != "device id is required" {
		t.Errorf("empty device id error = %v, want %q", got, "device id is required")
	}
	if stored := b3StoredRevokedAt(t, app, deviceID); stored != "" {
		t.Errorf("empty-id revoke wrote revoked_at %q, want untouched", stored)
	}
}

func TestWebDashboardRevokeB3_SaveFailureIs500AndWritesNothing(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "revoke-b3-save@test.com")
	deviceID := b3RevokeDeviceID(t, app, tenantID)

	fault := &sliceQFaultApp{App: app, failSave: "tenant_machines"}
	rec := b3RevokeCall(fault, token, deviceID)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("save failure: got %d, want 500 (%s)", rec.Code, rec.Body.String())
	}
	if got := b3RevokeBody(t, rec)["error"]; got != "revoke failed" {
		t.Errorf("save failure error = %v, want %q", got, "revoke failed")
	}
	if stored := b3StoredRevokedAt(t, app, deviceID); stored != "" {
		t.Errorf("failed save left revoked_at %q, want untouched", stored)
	}

	// The fault was transient: the same revoke against the real app
	// succeeds, proving the 500 left no partial state behind.
	rec = b3RevokeCall(app, token, deviceID)
	if rec.Code != http.StatusOK {
		t.Fatalf("retry after save failure: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
	if stored := b3StoredRevokedAt(t, app, deviceID); stored == "" {
		t.Error("retry after save failure did not persist revoked_at")
	}
}

func TestWebDashboardRevokeB3_LookupDBErrorIs500Not404(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "revoke-b3-lookup@test.com")
	deviceID := b3RevokeDeviceID(t, app, tenantID)

	// A genuine database failure must not masquerade as a missing device.
	dbFault := &b3RevokeApp{App: app, findMachineErr: errors.New("b3 injected lookup fault")}
	rec := b3RevokeCall(dbFault, token, deviceID)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("lookup DB error: got %d, want 500 (%s)", rec.Code, rec.Body.String())
	}
	if got := b3RevokeBody(t, rec)["error"]; got != "revoke failed" {
		t.Errorf("lookup DB error body = %v, want %q (not \"device not found\")", got, "revoke failed")
	}
	if stored := b3StoredRevokedAt(t, app, deviceID); stored != "" {
		t.Errorf("lookup failure wrote revoked_at %q, want untouched", stored)
	}

	// A wrapped not-found is still a 404: the distinction is
	// errors.Is(err, sql.ErrNoRows), not "any error is a 500".
	notFound := &b3RevokeApp{App: app, findMachineErr: fmt.Errorf("query: %w", sql.ErrNoRows)}
	rec = b3RevokeCall(notFound, token, deviceID)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("wrapped ErrNoRows: got %d, want 404 (%s)", rec.Code, rec.Body.String())
	}
	if got := b3RevokeBody(t, rec)["error"]; got != "device not found" {
		t.Errorf("wrapped ErrNoRows error = %v, want %q", got, "device not found")
	}

	// Neither fault poisoned the session or the device: a real revoke
	// still succeeds afterwards.
	rec = b3RevokeCall(app, token, deviceID)
	if rec.Code != http.StatusOK {
		t.Fatalf("revoke after lookup faults: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
}

func TestWebDashboardRevokeB3_RepeatRevokeReturnsSameRFC3339Timestamp(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "revoke-b3-idempotent@test.com")
	deviceID := b3RevokeDeviceID(t, app, tenantID)

	first := b3RevokeCall(app, token, deviceID)
	if first.Code != http.StatusOK {
		t.Fatalf("first revoke: got %d, want 200 (%s)", first.Code, first.Body.String())
	}
	firstAt, _ := b3RevokeBody(t, first)["revoked_at"].(string)
	if _, err := time.Parse(time.RFC3339, firstAt); err != nil {
		t.Fatalf("first revoked_at %q is not RFC3339: %v", firstAt, err)
	}

	second := b3RevokeCall(app, token, deviceID)
	if second.Code != http.StatusOK {
		t.Fatalf("repeat revoke: got %d, want 200 (%s)", second.Code, second.Body.String())
	}
	secondAt, _ := b3RevokeBody(t, second)["revoked_at"].(string)
	if secondAt != firstAt {
		t.Errorf("repeat revoked_at = %q, want the original %q", secondAt, firstAt)
	}
	if stored := b3StoredRevokedAt(t, app, deviceID); stored != firstAt {
		t.Errorf("stored revoked_at = %q, want %q", stored, firstAt)
	}
}

func TestWebDashboardRevokeB3_ConcurrentDoubleRevokeWritesOnce(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "revoke-b3-race@test.com")
	deviceID := b3RevokeDeviceID(t, app, tenantID)

	wrapped := &b3RevokeApp{App: app, barrier: true, loadRelease: make(chan struct{})}
	recs := make([]*httptest.ResponseRecorder, 2)
	var wg sync.WaitGroup
	for i := range recs {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			recs[i] = b3RevokeCall(wrapped, token, deviceID)
		}(i)
	}
	wg.Wait()

	revokedAts := make([]string, 2)
	for i, rec := range recs {
		if rec.Code != http.StatusOK {
			t.Fatalf("concurrent revoke %d: got %d, want 200 (%s)", i, rec.Code, rec.Body.String())
		}
		revokedAts[i], _ = b3RevokeBody(t, rec)["revoked_at"].(string)
		if _, err := time.Parse(time.RFC3339, revokedAts[i]); err != nil {
			t.Errorf("concurrent revoke %d revoked_at %q is not RFC3339: %v", i, revokedAts[i], err)
		}
	}
	if revokedAts[0] != revokedAts[1] {
		t.Errorf("concurrent revokes returned different timestamps %q and %q",
			revokedAts[0], revokedAts[1])
	}
	if stored := b3StoredRevokedAt(t, app, deviceID); stored != revokedAts[0] {
		t.Errorf("stored revoked_at = %q, want the returned %q", stored, revokedAts[0])
	}
	// RFC3339 second resolution can mask a double write when both
	// callers land in the same second; the write count cannot. Exactly
	// one caller may take the write path, the other must observe the
	// committed revocation and answer idempotently.
	if got := wrapped.saves(); got != 1 {
		t.Errorf("concurrent double-revoke performed %d tenant_machines saves, want exactly 1", got)
	}
}
