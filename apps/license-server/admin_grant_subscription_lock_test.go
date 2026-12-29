package main

// Admin grant-subscription stale-snapshot / tenant-lock.
//
// handleAdminGrantSubscription fetched the tenant row with no tenant
// lock, checked for an active subscription, created a new active
// subscription, and saved the (possibly stale) tenant row to flip its
// status. Two concurrent grants could both pass the active check and
// stack two active subscriptions (the later shadows the earlier), and
// a concurrent tenant-row write landing between fetch and the status
// flip save (contact edit, region move, revoke) was overwritten by
// the stale snapshot. Admin activate/revoke/renew/tier-override and
// the tenant-facing renew/pause/resume paths all hold tenantLocks;
// grant-subscription — the revival path those handlers point at —
// must serialize on the same lock, with the active check, the create,
// and the tenant flip all inside it and the tenant row re-fetched
// under it.

import (
	"net/http"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// grantWhileLockHeld starts a grant-subscription request while the
// per-tenant lock is held the way a concurrent tenant writer holds
// it, asserts the handler waits, runs land (the concurrent write)
// under the lock, then releases and returns the response.
func grantWhileLockHeld(t *testing.T, mux http.Handler, tenantID string, land func()) (int, string) {
	t.Helper()
	unlock := tenantLocks.lock(tenantID)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodPost,
			"/api/v1/admin/tenants/"+tenantID+"/grant-subscription",
			lifecycleAdminKey,
			`{"tier_key":"pro","months":6,"reason":"transfer payment"}`)
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("grant-subscription completed (%d: %s) while tenant lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	land()
	unlock()

	select {
	case r := <-done:
		return r.code, r.body
	case <-time.After(10 * time.Second):
		t.Fatalf("grant-subscription did not complete after tenant lock released")
		return 0, ""
	}
}

func TestAdminGrantSubscription_SerializesOnTenantLockAndKeepsFreshFields(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "grant-lock@test.com", "revoked")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	code, body := grantWhileLockHeld(t, mux, tenant.Id, func() {
		// A contact edit lands under the lock.
		fresh, err := app.FindRecordById("tenants", tenant.Id)
		if err != nil {
			t.Fatalf("seed tenant lookup: %v", err)
		}
		fresh.Set("phone", "+6281200000000")
		if err := app.Save(fresh); err != nil {
			t.Fatalf("land contact edit: %v", err)
		}
	})
	if code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", code, body)
	}

	got, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		t.Fatalf("reload tenant: %v", err)
	}
	if got.GetString("status") != "active" {
		t.Errorf("status = %q, want active", got.GetString("status"))
	}
	if got.GetString("phone") != "+6281200000000" {
		t.Errorf("phone = %q, want +6281200000000 (fresh contact edit kept, not stale snapshot)", got.GetString("phone"))
	}
	if sub := findSubFor(t, app, tenant.Id); sub == nil || sub.GetString("status") != "active" {
		t.Errorf("expected one active subscription after grant, got %v", sub)
	}
}

// A concurrent grant (or webhook provisioning) landing first must
// make this grant refuse with the existing active-subscription 409
// instead of stacking a second active subscription: the
// check-then-create is only sound inside the lock.
func TestAdminGrantSubscription_ConcurrentActiveSubRefusedNotStacked(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "grant-stack@test.com", "revoked")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	code, body := grantWhileLockHeld(t, mux, tenant.Id, func() {
		subCol, err := app.FindCollectionByNameOrId("subscriptions")
		if err != nil {
			t.Fatalf("subscriptions collection: %v", err)
		}
		sub := core.NewRecord(subCol)
		sub.Set("tenant_id", []string{tenant.Id})
		sub.Set("tier_key", "pro")
		sub.Set("status", "active")
		sub.Set("payment_provider", "manual")
		sub.Set("starts_at", time.Now().UTC().Format(time.RFC3339))
		sub.Set("expires_at", time.Now().UTC().AddDate(0, 6, 0).Format(time.RFC3339))
		sub.Set("signature", "test")
		sub.Set("signed_payload", "{}")
		if err := app.Save(sub); err != nil {
			t.Fatalf("land concurrent active subscription: %v", err)
		}
	})
	if code != http.StatusConflict {
		t.Fatalf("expected 409 active-subscription conflict, got %d: %s", code, body)
	}

	subs, err := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 0, 0,
		map[string]any{"tid": tenant.Id})
	if err != nil {
		t.Fatalf("list subscriptions: %v", err)
	}
	if len(subs) != 1 {
		t.Errorf("subscriptions = %d, want exactly 1 (grant refused, not stacked)", len(subs))
	}
}
