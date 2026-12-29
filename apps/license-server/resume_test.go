package main

// Regression test for the stale-snapshot resume clobber.
//
// runAutoResumeScanner queries paused subscriptions BEFORE taking the
// per-tenant lock, then hands that in-memory record to
// resumeSubscription once the lock is held. If, between the query and
// the lock, the tenant manually resumed, renewed (paid period
// extended), and paused again, the scanner record is a stale snapshot
// of the FIRST pause. resumeSubscription must refuse to act on it:
// trusting the snapshot would cancel the new pause, clear its window,
// and rewind expires_at to the pre-renewal value plus the first
// pause credit — silently wiping a paid renewal.

import (
	"testing"
	"time"
)

func TestResumeSubscription_RefusesStaleSnapshotAfterResumeRenewRepause(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenantID := "resumestale0001" // 15 chars
	seedTenant(t, app, tenantID, "resumestale-key-0001", "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "paused")

	now := time.Now().UTC()
	seeded := webResumeSub(t, app, tenantID)
	seeded.Set("paused_at", now.Add(-100*24*time.Hour))
	seeded.Set("paused_until", now.Add(-10*24*time.Hour))
	if err := app.Save(seeded); err != nil {
		t.Fatalf("set first pause window: %v", err)
	}

	// The scanner snapshot: fetched before the tenant lock, exactly as
	// runAutoResumeScanner fetches it.
	stale := webResumeSub(t, app, tenantID)

	// Meanwhile the tenant manually resumes the first pause...
	fresh := webResumeSub(t, app, tenantID)
	if _, _, _, _, err := resumeSubscription(app, fresh, now); err != nil {
		t.Fatalf("manual resume of first pause: %v", err)
	}

	// ...renews (paid period extended a year) and pauses again.
	current := webResumeSub(t, app, tenantID)
	renewedExpiry := current.GetDateTime("expires_at").Time().AddDate(1, 0, 0)
	current.Set("expires_at", renewedExpiry)
	current.Set("status", "paused")
	current.Set("paused_at", now)
	current.Set("paused_until", now.AddDate(0, 1, 0))
	if err := app.Save(current); err != nil {
		t.Fatalf("renew + re-pause: %v", err)
	}

	// The stale scanner snapshot must now be refused, not applied.
	if _, _, _, _, err := resumeSubscription(app, stale, now); err == nil {
		t.Fatal("stale snapshot resume must be refused, got nil error")
	}

	after := webResumeSub(t, app, tenantID)
	if got := after.GetString("status"); got != "paused" {
		t.Errorf("new pause must survive stale resume: status = %q, want paused", got)
	}
	if got := after.GetDateTime("expires_at").Time(); !got.Equal(renewedExpiry) {
		t.Errorf("renewed expiry must not be rewound: got %v, want %v", got, renewedExpiry)
	}
	if after.GetDateTime("paused_until").IsZero() {
		t.Error("new pause window must not be cleared by stale resume")
	}
}
