package main

// Admin delete-tenant stale-snapshot / tenant-lock.
//
// handleAdminDeleteTenant fetched the tenant row with no tenant lock,
// checked confirm_email against that snapshot, then ran the erasure
// cascade. Every other admin tenant writer (activate/revoke/renew/
// tier-override/grant/contact-edit/region/revoke-device) and the
// tenant-facing renew/pause/resume and webhook paths serialize on
// tenantLocks; erasure did not. Two races follow: (1) a contact edit
// landing between fetch and cascade changes the tenant email, so the
// confirm_email guard passes against an address the tenant no longer
// holds and the wrong-identity row is erased; (2) a grant/activate/
// webhook creating a subscription, machine, or license-key linkage
// between the cascade reads leaves live rows attached to a deleted
// tenant (cascadeDelete:false), including a paid key that stays
// activatable after erasure. The delete must serialize on the same
// lock and re-fetch the tenant row under it, holding the lock through
// the cascade, mirroring handleAdminUpdateTenant.

import (
	"net/http"
	"testing"
	"time"
)

// TestAdminDeleteTenant_SerializesOnTenantLockAndRefusesStaleConfirm
// holds the per-tenant lock the way a concurrent tenant writer does,
// asserts the delete waits for it, lands a contact edit (email change)
// under the lock, then releases and asserts the delete refused on the
// fresh row: confirm_email names the old address, so it must 400 and
// leave the tenant intact.
func TestAdminDeleteTenant_SerializesOnTenantLockAndRefusesStaleConfirm(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "delete-lock-old@test.com", "active")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	unlock := tenantLocks.lock(tenant.Id)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodDelete,
			"/api/v1/admin/tenants/"+tenant.Id,
			lifecycleAdminKey, `{"confirm_email":"delete-lock-old@test.com","reason":"lock test"}`)
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("admin delete-tenant completed (%d: %s) while tenant lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// A contact edit lands under the lock: the tenant's email changes,
	// so the confirm_email in flight no longer names this tenant.
	fresh, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		unlock()
		t.Fatalf("seed tenant lookup: %v", err)
	}
	fresh.Set("email", "delete-lock-new@test.com")
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land contact edit: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusBadRequest {
			t.Fatalf("expected 400 confirm mismatch on fresh row, got %d: %s", r.code, r.body)
		}
	case <-time.After(10 * time.Second):
		t.Fatalf("admin delete-tenant did not complete after tenant lock released")
	}

	got, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		t.Fatalf("tenant must survive refused delete: %v", err)
	}
	if got.GetString("email") != "delete-lock-new@test.com" {
		t.Errorf("email = %q, want delete-lock-new@test.com (fresh edit kept)", got.GetString("email"))
	}
}
