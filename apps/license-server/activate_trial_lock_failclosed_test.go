package main

// Activation-time trial lock lookup failure: enforceTrialLock used to
// treat ANY trial_registrations lookup error as "no claim yet", then
// attempt a fresh registration; when that save hit the unique
// hardware_fingerprint index (the device was already claimed by a
// different tenant) the save failure degraded to allow, so a database
// error at mint time silently bypassed the one-trial-per-device lock
// the /trial claim endpoint already fails closed on. Only
// sql.ErrNoRows means "first claim"; any other lookup error must
// propagate as a non-denial error (handler answers generic 500, mints
// nothing) and register nothing.

import (
	"errors"
	"testing"
)

func TestEnforceTrialLock_LookupDBErrorFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "lockfailclosed1", "lockfailclosedkey1", "active")
	seedTenant(t, app, "lockfailclosed2", "lockfailclosedkey2", "active")
	seedTrialRegistration(t, app, trialFP1, "lockfailclosed1")

	// Control: a healthy lookup still denies a different tenant.
	if err := enforceTrialLock(app, trialFP1, "", "lockfailclosed2", 14); err == nil {
		t.Fatal("healthy lookup for different tenant = nil, want trialLockDenied")
	} else if _, denied := err.(*trialLockDenied); !denied {
		t.Fatalf("healthy lookup err = %T %v, want *trialLockDenied", err, err)
	}

	// Database error on the existing-claim lookup: fail closed, do not
	// read as a first claim and do not degrade through the save path.
	faulty := &sliceMFaultApp{App: app, failQuery: "trial_registrations"}
	lockErr := enforceTrialLock(faulty, trialFP1, "", "lockfailclosed2", 14)
	if lockErr == nil || !errors.Is(lockErr, errInjectedFault) {
		t.Fatalf("enforceTrialLock with lookup DB error = %v, want wrapped injected fault", lockErr)
	}
	if _, denied := lockErr.(*trialLockDenied); denied {
		t.Errorf("enforceTrialLock rendered a DB error as a denial: %v", lockErr)
	}
	rows, err := app.FindRecordsByFilter("trial_registrations", "", "", 0, 0)
	if err != nil {
		t.Fatalf("list trial registrations: %v", err)
	}
	if len(rows) != 1 {
		t.Errorf("trial registrations after refused lookup = %d, want 1 (nothing new registered)", len(rows))
	}

	// Same for a fingerprint with no claim yet: an unreadable lock
	// store must not mint a first claim while its state is unknown.
	faulty = &sliceMFaultApp{App: app, failQuery: "trial_registrations"}
	lockErr = enforceTrialLock(faulty, trialFP2, "", "lockfailclosed2", 14)
	if lockErr == nil || !errors.Is(lockErr, errInjectedFault) {
		t.Fatalf("enforceTrialLock first-claim lookup DB error = %v, want wrapped injected fault", lockErr)
	}
	rows, err = app.FindRecordsByFilter("trial_registrations", "", "", 0, 0)
	if err != nil {
		t.Fatalf("list trial registrations: %v", err)
	}
	if len(rows) != 1 {
		t.Errorf("trial registrations after refused first claim = %d, want 1", len(rows))
	}
}
