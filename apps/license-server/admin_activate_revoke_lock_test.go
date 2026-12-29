package main

// Admin activate/revoke stale-snapshot / tenant-lock.
//
// handleAdminActivate and handleAdminRevoke fetched the tenant row
// with no tenant lock, set status, and saved the whole record. A
// concurrent tenant-row write landing between fetch and save (admin
// contact edit, region move, grant-subscription status flip, email
// verification, password change) was overwritten by the stale
// snapshot: the newer field silently reverted while the status flip
// reported success. The tenant-facing renew/pause/resume paths and
// admin renew/tier-override all hold tenantLocks; activate/revoke
// must serialize on the same lock and fetch the tenant row only
// under it. Unlike renew/tier-override — which fetch the tenant
// before the lock but only use its id, fetching the subscription
// (the row they save) under the lock — here the tenant row itself
// is the saved record, so the lock is taken on the path id first
// and the row fetched under it.

import (
	"net/http"
	"testing"
	"time"
)

// adminStatusFlipSerializesOnTenantLock holds the per-tenant lock the
// way a concurrent tenant writer does, asserts the status-flip
// handler waits for it, lands a contact edit under the lock, then
// releases and asserts the flip applied to the fresh row: status
// flipped, concurrent phone edit kept (not rewound to the stale
// snapshot's empty phone).
func adminStatusFlipSerializesOnTenantLock(t *testing.T, action, email, wantStatus string) {
	t.Helper()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, email)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	unlock := tenantLocks.lock(tenantID)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodPost,
			"/api/v1/admin/tenants/"+tenantID+"/"+action,
			"Bearer secret-admin-key", "")
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("admin %s completed (%d: %s) while tenant lock held — not serialized", action, r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// A contact edit lands under the lock.
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		unlock()
		t.Fatalf("seed tenant lookup: %v", err)
	}
	tenant.Set("phone", "+6281200000000")
	if err := app.Save(tenant); err != nil {
		unlock()
		t.Fatalf("land contact edit: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", r.code, r.body)
		}
	case <-time.After(10 * time.Second):
		t.Fatalf("admin %s did not complete after tenant lock released", action)
	}

	got, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("reload tenant: %v", err)
	}
	if got.GetString("status") != wantStatus {
		t.Errorf("status = %q, want %q", got.GetString("status"), wantStatus)
	}
	if got.GetString("phone") != "+6281200000000" {
		t.Errorf("phone = %q, want +6281200000000 (fresh contact edit kept, not stale snapshot)", got.GetString("phone"))
	}
}

func TestAdminActivate_SerializesOnTenantLockAndKeepsFreshFields(t *testing.T) {
	adminStatusFlipSerializesOnTenantLock(t, "activate", "activate-lock@test.com", "active")
}

func TestAdminRevoke_SerializesOnTenantLockAndKeepsFreshFields(t *testing.T) {
	adminStatusFlipSerializesOnTenantLock(t, "revoke", "revoke-lock@test.com", "revoked")
}
