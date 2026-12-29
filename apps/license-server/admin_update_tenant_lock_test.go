package main

// Admin update-tenant stale-snapshot / tenant-lock.
//
// handleAdminUpdateTenant fetched the tenant row with no tenant lock,
// edited email/phone on it, and saved the whole record. A concurrent
// tenant-row write landing between fetch and save (admin revoke or
// activate status flip, grant-subscription un-revoke, region move)
// was overwritten by the stale snapshot: a phone edit racing a revoke
// silently restored status=active while reporting success. The
// tenant-facing renew/pause/resume paths and the admin
// activate/revoke/renew/tier-override/grant paths all hold
// tenantLocks; the contact edit must serialize on the same lock and
// re-fetch the tenant row under it, mirroring
// handleAdminGrantSubscription in the same file (the fetch before the
// lock only proves existence for the 404/body-validation order; the
// row saved is the one re-fetched under the lock).

import (
	"net/http"
	"testing"
	"time"
)

// TestAdminUpdateTenant_SerializesOnTenantLockAndKeepsFreshStatus
// holds the per-tenant lock the way a concurrent tenant writer does,
// asserts the contact edit waits for it, lands a revoke (status flip)
// under the lock, then releases and asserts the edit applied to the
// fresh row: phone updated, revocation kept (not rewound to the stale
// snapshot's active status).
func TestAdminUpdateTenant_SerializesOnTenantLockAndKeepsFreshStatus(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "update-lock@test.com", "active")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	unlock := tenantLocks.lock(tenant.Id)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodPatch,
			"/api/v1/admin/tenants/"+tenant.Id,
			lifecycleAdminKey, `{"phone":"+62 812-0000"}`)
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("admin update-tenant completed (%d: %s) while tenant lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// A revoke lands under the lock.
	fresh, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		unlock()
		t.Fatalf("seed tenant lookup: %v", err)
	}
	fresh.Set("status", "revoked")
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land revoke: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", r.code, r.body)
		}
	case <-time.After(10 * time.Second):
		t.Fatalf("admin update-tenant did not complete after tenant lock released")
	}

	got, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		t.Fatalf("reload tenant: %v", err)
	}
	if got.GetString("phone") != "+62 812-0000" {
		t.Errorf("phone = %q, want +62 812-0000 (contact edit applied)", got.GetString("phone"))
	}
	if got.GetString("status") != "revoked" {
		t.Errorf("status = %q, want revoked (fresh revoke kept, not stale snapshot)", got.GetString("status"))
	}
}
