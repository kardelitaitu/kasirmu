package main

// Admin revoke-device stale-snapshot / tenant-lock.
//
// handleAdminRevokeDevice fetched the tenant_machines row with no
// tenant lock, checked revoked_at on it, then set revoked_at and
// saved the whole record. Its tenant-facing twin
// handleWebRevokeDevice already serializes load-check-save on
// tenantLocks, and grant-subscription clears device revocations
// under the same lock — but the admin path held nothing, so it
// raced both: against a web revoke it could overwrite the first
// revoked_at with a second timestamp (breaking the idempotent
// one-timestamp answer), and against a grant un-revoke its stale
// save re-revoked a device the grant had just released. The admin
// revoke must serialize on the same per-tenant lock and load the
// machine row under it, mirroring handleWebRevokeDevice.

import (
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// TestAdminRevokeDevice_SerializesOnTenantLockAndKeepsFirstTimestamp
// holds the per-tenant lock the way a concurrent device writer
// does, asserts the admin revoke waits for it, lands a first revoke
// (a fixed revoked_at) under the lock, then releases and asserts
// the admin call answered idempotently with that first timestamp
// instead of overwriting it from its stale snapshot.
func TestAdminRevokeDevice_SerializesOnTenantLockAndKeepsFirstTimestamp(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "revoke-device-lock@test.com", "active")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	machCol, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		t.Fatalf("tenant_machines collection: %v", err)
	}
	machine := core.NewRecord(machCol)
	machine.Set("tenant_id", tenant.Id)
	machine.Set("machine_id", "revoke-device-lock-machine")
	if err := app.Save(machine); err != nil {
		t.Fatalf("save machine: %v", err)
	}

	unlock := tenantLocks.lock(tenant.Id)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodPost,
			"/api/v1/admin/tenants/"+tenant.Id+"/devices/"+machine.Id+"/revoke",
			lifecycleAdminKey, "")
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("admin revoke-device completed (%d: %s) while tenant lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// A first revoke (the tenant's own web revoke) lands under the lock.
	const firstRevokedAt = "2026-09-01T00:00:00Z"
	fresh, err := app.FindRecordById("tenant_machines", machine.Id)
	if err != nil {
		unlock()
		t.Fatalf("seed machine lookup: %v", err)
	}
	fresh.Set("revoked_at", firstRevokedAt)
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land first revoke: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", r.code, r.body)
		}
		if !strings.Contains(r.body, firstRevokedAt) {
			t.Errorf("body = %s, want idempotent answer carrying first revoked_at %s", r.body, firstRevokedAt)
		}
	case <-time.After(10 * time.Second):
		t.Fatalf("admin revoke-device did not complete after tenant lock released")
	}

	got, err := app.FindRecordById("tenant_machines", machine.Id)
	if err != nil {
		t.Fatalf("reload machine: %v", err)
	}
	if gotAt := formatDateField(got, "revoked_at"); gotAt != firstRevokedAt {
		t.Errorf("revoked_at = %q, want %q (first revoke kept, not overwritten)", gotAt, firstRevokedAt)
	}
}
