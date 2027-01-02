package main

// Resume pause-credit cap: pauseSubscription only ever writes a
// 1-3 month window (pause_months is validated 1..3), but
// resumeSubscription credited the FULL stored window however long
// it was -- the cap was paused_until itself. A garbled, legacy, or
// imported pause row naming a year-long window (or no paused_until
// at all, which removed the cap entirely) therefore credited a
// year or more of unpaid term to expires_at and re-signed it.
// The credit must never exceed the longest pause the pause door
// can write (3 calendar months from paused_at); a legitimate
// window is at or under that bound by construction, so no real
// pause loses credit.

import (
	"testing"
	"time"
)

func TestResumeSubscription_PauseCreditCappedAtMaxPause(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	now := time.Now().UTC()

	// Garbled window: paused two years ago until one year ago.
	tenantID := "resumecapgarb01" // 15 chars
	seedTenant(t, app, tenantID, "resumecapgarb-key-01", "active")
	seedSubscriptionForPause(t, app, tenantID, "plus", "paused")
	sub := webResumeSub(t, app, tenantID)
	pausedAt := now.AddDate(-2, 0, 0)
	originalExpiry := now.AddDate(1, 0, 0)
	sub.Set("paused_at", pausedAt)
	sub.Set("paused_until", now.AddDate(-1, 0, 0))
	sub.Set("expires_at", originalExpiry)
	if err := app.Save(sub); err != nil {
		t.Fatalf("seed garbled pause window: %v", err)
	}

	_, _, newExpiry, extension, err := resumeSubscription(app, webResumeSub(t, app, tenantID), now)
	if err != nil {
		t.Fatalf("resume garbled window: %v", err)
	}
	wantExtension := pausedAt.AddDate(0, 3, 0).Sub(pausedAt)
	if diff := extension - wantExtension; diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("garbled-window credit = %v, want capped at max pause %v", extension, wantExtension)
	}
	if want := originalExpiry.Add(wantExtension); newExpiry.Sub(want) > 2*time.Minute || want.Sub(newExpiry) > 2*time.Minute {
		t.Errorf("garbled-window expiry = %v, want %v (original + capped credit)", newExpiry, want)
	}
	if got := webResumeSub(t, app, tenantID).GetString("status"); got != "active" {
		t.Errorf("garbled-window resume status = %q, want active", got)
	}

	// Control: a legitimate 30-day window resumed late still earns
	// its full planned credit.
	controlID := "resumecapctrl01" // 15 chars
	seedTenant(t, app, controlID, "resumecapctrl-key-01", "active")
	seedSubscriptionForPause(t, app, controlID, "plus", "paused")
	control := webResumeSub(t, app, controlID)
	control.Set("paused_at", now.Add(-40*24*time.Hour))
	control.Set("paused_until", now.Add(-10*24*time.Hour))
	control.Set("expires_at", originalExpiry)
	if err := app.Save(control); err != nil {
		t.Fatalf("seed legit pause window: %v", err)
	}
	_, _, _, controlExtension, err := resumeSubscription(app, webResumeSub(t, app, controlID), now)
	if err != nil {
		t.Fatalf("resume legit window: %v", err)
	}
	if diff := controlExtension - 30*24*time.Hour; diff < -2*time.Minute || diff > 2*time.Minute {
		t.Errorf("legit-window credit = %v, want full 30 days", controlExtension)
	}
}
