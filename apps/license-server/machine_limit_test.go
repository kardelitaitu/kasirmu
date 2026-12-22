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
	if msg, err := machineLimitExceeded(app, tenantID, quotaDevC, "plus", 2); err != nil || msg != "" {
		t.Fatalf("a revoked machine still consumes a seat (err=%v): %s", err, msg)
	}

	// The live machine still counts: at a cap of one, the next new device is
	// refused, and re-activating that live machine stays allowed.
	if msg, err := machineLimitExceeded(app, tenantID, quotaDevD, "free", 1); err != nil || msg == "" {
		t.Fatalf("the live machine must keep consuming the free tier's single seat (err=%v, msg=%q)", err, msg)
	}
	if msg, err := machineLimitExceeded(app, tenantID, quotaDevA, "free", 1); err != nil || msg != "" {
		t.Fatalf("re-activating an already registered live machine must be allowed (err=%v): %s", err, msg)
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

	if msg, err := machineLimitExceeded(app, tenantID, quotaDevC, "free", 1); err != nil || msg != "" {
		t.Fatalf("every seat was revoked, so the free tier's seat is free (err=%v): %s", err, msg)
	}
}

// TestMachineLimitFailsClosedWhenTheSeatQueryCannotRun pins the other half of
// LIC-02's follow-up: an unreadable tenant_machines collection used to read as
// zero seats (`machines, _ := ...`) and admit the activation. The query error
// is now returned to the caller, which answers 500 instead of guessing.
func TestMachineLimitFailsClosedWhenTheSeatQueryCannotRun(t *testing.T) {
	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{"tenant_machines": true})
	defer app.Cleanup()

	msg, err := machineLimitExceeded(app, "missingcollection001", quotaDevA, "free", 1)
	if err == nil {
		t.Fatalf("expected a seat-query error when tenant_machines is missing, got msg=%q", msg)
	}
	if msg != "" {
		t.Fatalf("an unreadable seat query must not become a limit message, got %q", msg)
	}
}
