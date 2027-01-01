package main

// Tier-override must recompute grace_until from the NEW tier, like every
// other re-sign path (renew, grant, webhooks all call
// calculateGraceUntil). The override handler re-signed with the stored
// grace_until untouched, so an enterprise->free downgrade kept the
// 60-day enterprise grace in the record, the signed payload, and
// /status, while a pro->premium upgrade never received the published
// 30-day premium window (expiry.go offlineGraceDays).

import (
	"encoding/json"
	"net/http"
	"testing"
	"time"
)

func TestAdminTierOverride_RecomputesGraceFromNewTier(t *testing.T) {
	for _, tc := range []struct {
		name          string
		tier          string
		wantGraceDays int
	}{
		{"upgrade_to_premium", "premium", 30},
		{"downgrade_to_free", "free", 7},
	} {
		t.Run(tc.name, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			tenantID, _ := seedDashboardTenant(t, app, "override-grace-"+tc.name+"@test.com")
			t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

			subs, err := app.FindRecordsByFilter("subscriptions",
				"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
			if err != nil || len(subs) == 0 {
				t.Fatalf("seed sub lookup: %v", err)
			}
			// Seeded tier is pro (14-day grace): expiry a year past
			// the seeded snapshot, grace expiry+14d. The override
			// must move grace to the new tier's window, not keep
			// the pro one.
			expiry := futureSeedExpiry().AddDate(1, 0, 0)
			subs[0].Set("expires_at", expiry.Format(time.RFC3339))
			subs[0].Set("grace_until", expiry.AddDate(0, 0, 14).Format(time.RFC3339))
			if err := app.Save(subs[0]); err != nil {
				t.Fatalf("seed expiry/grace: %v", err)
			}

			rec := doJSON(mux, http.MethodPost,
				"/api/v1/admin/tenants/"+tenantID+"/tier-override",
				"Bearer secret-admin-key",
				`{"tier_key":"`+tc.tier+`","reason":"probe"}`)
			if rec.Code != http.StatusOK {
				t.Fatalf("tier-override to %s: expected 200, got %d: %s",
					tc.tier, rec.Code, rec.Body.String())
			}

			got, err := app.FindRecordById("subscriptions", subs[0].Id)
			if err != nil {
				t.Fatalf("reload sub: %v", err)
			}
			want := expiry.AddDate(0, 0, tc.wantGraceDays)
			if !got.GetDateTime("grace_until").Time().Equal(want) {
				t.Errorf("record grace_until = %s, want %s (new tier %s window)",
					got.GetDateTime("grace_until").Time().Format(time.RFC3339),
					want.Format(time.RFC3339), tc.tier)
			}
			var payload SubscriptionPayload
			if err := json.Unmarshal([]byte(got.GetString("signed_payload")), &payload); err != nil {
				t.Fatalf("parse signed payload: %v", err)
			}
			if payload.GraceUntil != want.Format(time.RFC3339) {
				t.Errorf("signed payload grace_until = %q, want %q",
					payload.GraceUntil, want.Format(time.RFC3339))
			}
			if payload.TierKey != tc.tier {
				t.Errorf("signed payload tier_key = %q, want %q", payload.TierKey, tc.tier)
			}
		})
	}
}
