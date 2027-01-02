package main

// A present-but-null/blank period is not an omitted period. The
// omitted shape deliberately defaults to the yearly published amount
// (pinned in midtrans_checkout_wave2_test.go), but a body that names
// period and gives it no value used to decode to "" and take the same
// default -- so a checkout whose period failed to serialise charged
// the yearly amount (490000) instead of refusing, and persisted a
// yearly intent the webhook would honour on settlement. The website
// producer always sends monthly/yearly, so null/blank is never a
// legitimate shape. Mirrors the admin null/blank field refusals.

import (
	"net/http"
	"testing"
)

func TestMidtransSnapPresentBlankPeriodRefuses(t *testing.T) {
	resetRateLimiters()
	setMidtransEnv(t)
	t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year")
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "snapp0000000001", "snap-period-key", "active")
	token := "snap-period-token"
	webOtpStore.createSession(hashWebToken(token), "snapp0000000001")

	snapCalls := 0
	orig := createMidtransSnap
	createMidtransSnap = func(charge midtransSnapCharge) (midtransSnapResult, error) {
		snapCalls++
		return midtransSnapResult{Token: "snap-tok"}, nil
	}
	defer func() { createMidtransSnap = orig }()

	for _, body := range []string{
		`{"tier_key":"plus","period":null}`,
		`{"tier_key":"plus","period":""}`,
		`{"tier_key":"plus","period":" "}`,
	} {
		rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("body %s: got %d (%s), want 400", body, rec.Code, rec.Body.String())
		}
	}
	if snapCalls != 0 {
		t.Errorf("refused checkouts called Snap %d time(s), want 0", snapCalls)
	}
	if n := countRecords(t, app, "midtrans_checkout_intents"); n != 0 {
		t.Fatalf("refused checkouts persisted %d intents, want 0", n)
	}

	// The deliberate omitted-period default still works: yearly.
	rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil, `{"tier_key":"plus"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("period-omitted checkout: got %d (%s), want 200", rec.Code, rec.Body.String())
	}
	if snapCalls != 1 {
		t.Errorf("period-omitted checkout called Snap %d time(s), want 1", snapCalls)
	}
}
