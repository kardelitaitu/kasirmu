package main

// Twin of the billing-period-end bound (subscriptionTimes): paddleSetGrace
// honoured scheduled_change.effective_at / current_billing_period.ends_at
// verbatim, so a signed canceled/paused snapshot carrying an absurd
// timestamp (dashboard misconfiguration or provider anomaly) minted a
// signed grace_period payload whose grace_until ran millennia out —
// access long after the paid period, with no further payment. The house
// bound for a granted term is ten years; a grace candidate beyond it (or
// unparseable) is treated like an absent one and falls back to the paid
// period end already on the record.

import (
	"fmt"
	"net/http"
	"strings"
	"testing"
	"time"
)

func TestPaddleSetGraceAbsurdGraceUntilFallsBackToPaidPeriodEnd(t *testing.T) {
	now := time.Now().UTC().Truncate(time.Second)
	absurd := "9999-12-31T00:00:00Z" // fixed-date: absurd provider grace input the ten-year bound must reject, never a validity window
	insidePeriodEnd := now.AddDate(0, 2, 0)
	insideBound := now.AddDate(10, 0, -1)

	cases := []struct {
		name      string
		eventType string
		status    string
		extra     string
		// wantGrace resolves the expected grace_until from the
		// provisioned record's expires_at.
		wantGrace func(expires time.Time) time.Time
	}{
		{
			name:      "scheduled change absurd",
			eventType: "subscription.canceled",
			status:    "canceled",
			extra:     fmt.Sprintf(`,"scheduled_change": {"effective_at": %q, "status": "active"}`, absurd),
			wantGrace: func(expires time.Time) time.Time { return expires },
		},
		{
			name:      "scheduled change just beyond ten years",
			eventType: "subscription.canceled",
			status:    "canceled",
			extra: fmt.Sprintf(`,"scheduled_change": {"effective_at": %q, "status": "active"}`,
				now.AddDate(10, 0, 2).Format(time.RFC3339)),
			wantGrace: func(expires time.Time) time.Time { return expires },
		},
		{
			name:      "scheduled change unparseable",
			eventType: "subscription.canceled",
			status:    "canceled",
			extra:     `,"scheduled_change": {"effective_at": "not-a-date", "status": "active"}`,
			wantGrace: func(expires time.Time) time.Time { return expires },
		},
		{
			name:      "billing period end absurd",
			eventType: "subscription.paused",
			status:    "paused",
			extra: fmt.Sprintf(`,"current_billing_period": {"starts_at": %q, "ends_at": %q}`,
				now.AddDate(0, -1, 0).Format(time.RFC3339), absurd),
			wantGrace: func(expires time.Time) time.Time { return expires },
		},
		{
			name:      "billing period end inside bound still honoured",
			eventType: "subscription.paused",
			status:    "paused",
			extra: fmt.Sprintf(`,"current_billing_period": {"starts_at": %q, "ends_at": %q}`,
				now.AddDate(0, -1, 0).Format(time.RFC3339), insidePeriodEnd.Format(time.RFC3339)),
			wantGrace: func(expires time.Time) time.Time { return insidePeriodEnd },
		},
		{
			name:      "scheduled change inside bound still honoured",
			eventType: "subscription.canceled",
			status:    "canceled",
			extra: fmt.Sprintf(`,"scheduled_change": {"effective_at": %q, "status": "active"}`,
				insideBound.Format(time.RFC3339)),
			wantGrace: func(expires time.Time) time.Time { return insideBound },
		},
	}

	for i, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			resetPaddleDedup()
			setPaddleEnv(t)
			app, se := setupDirectApp(t)
			defer app.Cleanup()

			subID := fmt.Sprintf("sub_grace_bound_%d", i)
			provisionForEvents(t, app, se, subID)
			before, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", subID)
			if err != nil {
				t.Fatalf("provisioned subscription not found: %v", err)
			}
			expires := before.GetDateTime("expires_at").Time()
			want := tc.wantGrace(expires)

			body := fmt.Sprintf(`{
  "event_id": %q,
  "event_type": %q,
  "data": {
    "id": %q,
    "status": %q,
    "customer_id": "cus_lc_001",
    "items": [{"price": {"id": "pri_test_pro", "product_id": "pro_test"}, "quantity": 1}]%s
  }
}`, "evt_grace_bound_"+subID, tc.eventType, subID, tc.status, tc.extra)
			rec := sendPaddleEvent(t, se, body)
			if rec.Code != http.StatusOK {
				t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
			}

			subRec, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", subID)
			if err != nil {
				t.Fatalf("subscription not found: %v", err)
			}
			if subRec.GetString("status") != "grace_period" {
				t.Errorf("expected status grace_period, got %q", subRec.GetString("status"))
			}
			if got := subRec.GetDateTime("grace_until").Time(); !got.Equal(want) {
				t.Errorf("grace_until = %s, want %s (paid period end %s)",
					got.Format(time.RFC3339), want.Format(time.RFC3339), expires.Format(time.RFC3339))
			}
			if wantPayload := fmt.Sprintf(`"grace_until":%q`, want.Format(time.RFC3339)); !strings.Contains(subRec.GetString("signed_payload"), wantPayload) {
				t.Errorf("signed payload should carry %s, got: %s", wantPayload, subRec.GetString("signed_payload"))
			}
		})
	}
}
