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
		name      string
		tier      string
		wantGrace string
	}{
		{"upgrade_to_premium", "premium", "2028-01-31T00:00:00Z"},
		{"downgrade_to_free", "free", "2028-01-08T00:00:00Z"},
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
			// Seeded tier is pro (14-day grace): expires 2028-01-01,
			// grace 2028-01-15. The override must move grace to the
			// new tier's window, not keep the pro one.
			subs[0].Set("expires_at", "2028-01-01T00:00:00Z")
			subs[0].Set("grace_until", "2028-01-15T00:00:00Z")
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
			want, err := time.Parse(time.RFC3339, tc.wantGrace)
			if err != nil {
				t.Fatalf("parse want grace: %v", err)
			}
			if !got.GetDateTime("grace_until").Time().Equal(want) {
				t.Errorf("record grace_until = %s, want %s (new tier %s window)",
					got.GetDateTime("grace_until").Time().Format(time.RFC3339),
					tc.wantGrace, tc.tier)
			}
			var payload SubscriptionPayload
			if err := json.Unmarshal([]byte(got.GetString("signed_payload")), &payload); err != nil {
				t.Fatalf("parse signed payload: %v", err)
			}
			if payload.GraceUntil != tc.wantGrace {
				t.Errorf("signed payload grace_until = %q, want %q",
					payload.GraceUntil, tc.wantGrace)
			}
			if payload.TierKey != tc.tier {
				t.Errorf("signed payload tier_key = %q, want %q", payload.TierKey, tc.tier)
			}
		})
	}
}
