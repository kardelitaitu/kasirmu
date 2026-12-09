package main

// The seat-quota ENFORCEMENT side of the revocation contract.
//
// SCHEMA.md: "a revoked machine no longer counts against the seat quota". The
// detection side (findTenantsOverPosQuota) already applies that rule;
// machineLimitExceeded is the side that decides whether an activation is
// admitted, and it must apply the same one or a tenant who revoked every
// device stays locked out of a seat they no longer occupy.

import (
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// revokeMachine sets revoked_at the way the dashboard and status endpoints do.
func revokeMachine(t *testing.T, app core.App, machineID string) {
	t.Helper()
	rec, err := app.FindRecordById("tenant_machines", machineID)
	if err != nil {
		t.Fatalf("find machine %s: %v", machineID, err)
	}
	rec.Set("revoked_at", time.Now().UTC().Format(time.RFC3339))
	if err := app.Save(rec); err != nil {
		t.Fatalf("revoke machine %s: %v", machineID, err)
	}
}

// TestMachineLimitCountsOnlyUnrevokedMachines pins the rule at the enforcement
// point: one of two registered machines is revoked, so under a two-seat tier
// one seat must be free for a new device.
func TestMachineLimitCountsOnlyUnrevokedMachines(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	const tenantID = "revokedseats001"
	seedTenant(t, app, tenantID, "revokedseatkey1", "active")

	// Register through the production path: registerMachine sets the record id
	// to the machine fingerprint, which is what machineLimitExceeded compares.
	for _, id := range []string{quotaDevA, quotaDevB} {
		if _, err := registerMachine(app, id, tenantID, false); err != nil {
			t.Fatalf("register %s: %v", id, err)
		}
	}
	revokeMachine(t, app, quotaDevB)

	// Plus tier = two seats, one of them retired: the new device fits.
	if msg := machineLimitExceeded(app, tenantID, quotaDevC, "plus", 2); msg != "" {
		t.Fatalf("a revoked machine still consumes a seat: %s", msg)
	}

	// The live machine still counts: at a cap of one, the next new device is
	// refused, and re-activating that live machine stays allowed.
	if msg := machineLimitExceeded(app, tenantID, quotaDevD, "free", 1); msg == "" {
		t.Fatal("the live machine must keep consuming the free tier's single seat")
	}
	if msg := machineLimitExceeded(app, tenantID, quotaDevA, "free", 1); msg != "" {
		t.Fatalf("re-activating an already registered live machine must be allowed: %s", msg)
	}
}

// TestMachineLimitAllowsANewMachineWhenEverySeatWasRevoked: a tenant who
// retired every device occupies no seat at all.
func TestMachineLimitAllowsANewMachineWhenEverySeatWasRevoked(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	const tenantID = "revokedseats002"
	seedTenant(t, app, tenantID, "revokedseatkey2", "active")

	for _, id := range []string{quotaDevA, quotaDevB} {
		if _, err := registerMachine(app, id, tenantID, false); err != nil {
			t.Fatalf("register %s: %v", id, err)
		}
		revokeMachine(t, app, id)
	}

	if msg := machineLimitExceeded(app, tenantID, quotaDevC, "free", 1); msg != "" {
		t.Fatalf("every seat was revoked, so the free tier's seat is free: %s", msg)
	}
}
