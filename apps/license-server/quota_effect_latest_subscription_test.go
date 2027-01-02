package main

// Regression: two ACTIVE subscription rows for one tenant. Renewal saves
// the replacement before expiring the old row (renew.go crash-safety
// ordering), so a crash between the writes leaves both active, and every
// other reader resolves that state by latest starts_at. The quota
// detector iterated every active row, so the stale pre-upgrade cap
// flagged a tenant whose current cap covers its devices, and a tenant
// over both caps was reported twice (crowding the capped attention
// list). Only the latest active row carries the current cap.

import (
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// seedQuotaSubscriptionAt seeds one active subscription with an explicit
// starts_at and POS cap, which seedSubscriptionWithLimits cannot express.
func seedQuotaSubscriptionAt(t *testing.T, app core.App, tenantID, tierKey, startsAt string, maxPOSInstances int) {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatalf("subscriptions collection: %v", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("tenant_id", []string{tenantID})
	rec.Set("tier_key", tierKey)
	rec.Set("max_stores", 1)
	rec.Set("max_pos_instances", maxPOSInstances)
	rec.Set("allowed_types", "[]")
	rec.Set("status", "active")
	rec.Set("starts_at", startsAt)
	expiresAt := futureTestExpiry()
	rec.Set("expires_at", expiresAt.Format(time.RFC3339))
	rec.Set("grace_until", expiresAt.AddDate(0, 0, 14).Format(time.RFC3339))
	rec.Set("signed_payload", "{}")
	rec.Set("signature", "dummy-sig")
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed subscription: %v", err)
	}
}

func TestQuotaEffect_StaleActiveSubscriptionCapDoesNotFlagUpgradedTenant(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "quotaupgrade@test.com", "active")
	// Stale pre-upgrade row (cap 2) still marked active beside the
	// current row (cap 5); three devices are within the current cap.
	seedQuotaSubscriptionAt(t, app, tenant.Id, "pro", "2026-01-01T00:00:00Z", 2)
	seedQuotaSubscriptionAt(t, app, tenant.Id, "premium", "2026-06-01T00:00:00Z", 5)
	seedQuotaMachine(t, app, tenant.Id, quotaDevA, false)
	seedQuotaMachine(t, app, tenant.Id, quotaDevB, false)
	seedQuotaMachine(t, app, tenant.Id, quotaDevC, false)

	if found := findTenantsOverPosQuota(app); len(found) != 0 {
		t.Errorf("3 devices within the latest cap of 5 must not report, got %+v", found)
	}
}

func TestQuotaEffect_TenantOverBothActiveCapsReportedOnceAtLatestCap(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "quotabothcaps@test.com", "active")
	seedQuotaSubscriptionAt(t, app, tenant.Id, "plus", "2026-01-01T00:00:00Z", 1)
	seedQuotaSubscriptionAt(t, app, tenant.Id, "pro", "2026-06-01T00:00:00Z", 2)
	seedQuotaMachine(t, app, tenant.Id, quotaDevA, false)
	seedQuotaMachine(t, app, tenant.Id, quotaDevB, false)
	seedQuotaMachine(t, app, tenant.Id, quotaDevC, false)

	found := findTenantsOverPosQuota(app)
	if len(found) != 1 {
		t.Fatalf("expected exactly 1 over-quota entry for the tenant, got %d: %+v", len(found), found)
	}
	if found[0].active != 3 || found[0].cap != 2 || found[0].tierKey != "pro" {
		t.Errorf("reported active=%d cap=%d tier=%q, want 3/2/pro (latest row)", found[0].active, found[0].cap, found[0].tierKey)
	}
}
