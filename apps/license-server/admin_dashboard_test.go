package main

// Tests for the admin dashboard ACTION endpoints (admin_dashboard.go) —
// bug hunt round 7. B29: renew anchored the new expiry at time.Now(),
// silently destroying every remaining paid day of a live subscription.
// B30: tier-override accepted any string (unknown keys zeroed MRR).
// B31: the health endpoint hardcoded a stale version.

import (
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"
)

// ── B29: renew truncates remaining paid time ─────────────────────────

func TestAdminRenewB29_ExtendsFromCurrentExpiryNotNow(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "renew-b29@test.com")
	seededExpiry := findSubFor(t, app, tenantID).GetDateTime("expires_at").Time()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	// seedDashboardTenant's subscription expires a year out — in the
	// future at test time. Renewing +30d must extend THAT date.
	// The old code anchored at time.Now(): a subscription with months
	// of paid time left was silently truncated to now+30d.
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/tenants/"+tenantID+"/renew",
		"Bearer secret-admin-key", `{"days": 30}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	exp, err := time.Parse(time.RFC3339, body["expires_at"].(string))
	if err != nil {
		t.Fatalf("parse expires_at %v: %v", body["expires_at"], err)
	}
	want := seededExpiry.Add(30 * 24 * time.Hour)
	if !exp.Equal(want) {
		t.Fatalf("B29: expires_at=%s, want %s (extend from current expiry, not now)",
			exp.Format(time.RFC3339), want.Format(time.RFC3339))
	}
}

func TestAdminRenewB29_ExpiredSubStillRenewsFromNow(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "renew-b29-exp@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	// Push the seeded subscription's expiry into the past.
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
	if err != nil || len(subs) == 0 {
		t.Fatalf("seed sub lookup: %v", err)
	}
	subs[0].Set("expires_at", "2020-01-01T00:00:00Z")
	subs[0].Set("status", "expired")
	if err := app.Save(subs[0]); err != nil {
		t.Fatalf("expire sub: %v", err)
	}

	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/tenants/"+tenantID+"/renew",
		"Bearer secret-admin-key", `{"days": 30}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &body)
	exp, err := time.Parse(time.RFC3339, body["expires_at"].(string))
	if err != nil {
		t.Fatalf("parse expires_at: %v", err)
	}
	// Expired subs renew from NOW (max(now, oldExpiry) semantics) — not
	// stacked onto a two-year-old expiry.
	if exp.Before(time.Now().Add(29*24*time.Hour)) || exp.After(time.Now().Add(31*24*time.Hour)) {
		t.Fatalf("B29: expired sub should renew ~now+30d, got %s", exp.Format(time.RFC3339))
	}
}

// ── B30: tier-override accepts any string ────────────────────────────

func TestAdminTierOverrideB30_RejectsUnknownTier(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "override-b30@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	// An unknown tier_key silently zeroed the subscription's MRR
	// contribution (TierPriceUSD lookup misses → 0) and made the
	// dashboard pill render the raw garbage string.
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/tenants/"+tenantID+"/tier-override",
		"Bearer secret-admin-key", `{"tier_key":"not-a-tier","reason":"probe"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("B30: unknown tier must be 400, got %d: %s", rec.Code, rec.Body.String())
	}
	// And the subscription must be unchanged.
	subs, _ := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
	if len(subs) == 0 || subs[0].GetString("tier_key") != "pro" {
		t.Fatalf("B30: rejected override must not mutate the subscription, got %v", subs)
	}
}

// ── B31: health reports a stale version ──────────────────────────────

// repoVersion reads the workspace version from the root Cargo.toml, which is
// what scripts/release/bump-version.mjs treats as the source of truth.
func repoVersion(t *testing.T) string {
	t.Helper()
	// Tests run from apps/license-server, so the workspace root is two up.
	p, err := filepath.Abs(filepath.Join("..", "..", "Cargo.toml"))
	if err != nil {
		t.Fatalf("resolve Cargo.toml: %v", err)
	}
	b, err := os.ReadFile(p)
	if err != nil {
		t.Fatalf("read %s: %v", p, err)
	}
	m := regexp.MustCompile(`(?m)^version\s*=\s*"([^"]+)"`).FindSubmatch(b)
	if m == nil {
		t.Fatalf("no workspace version = \"...\" in %s", p)
	}
	return string(m[1])
}

func TestAdminHealthB31_ReportsCurrentVersion(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "health-b31@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/health", "Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	var body map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &body)

	// This assertion used to be `body["version"] != "0.0.34"` with a comment
	// calling itself "the bump reminder" — but the const it tested was also
	// 0.0.34, so it compared a literal against itself and could never fire.
	// That is exactly how admin_dashboard.go sat at 0.0.34 through the 0.0.36
	// bump while the test stayed green: the endpoint reported a version two
	// releases stale, which is the precise defect B31 was filed to prevent.
	//
	// Deriving the expectation from Cargo.toml makes it a real check: bump the
	// version without updating the Go const (or bump-version.mjs's list) and
	// this fails.
	want := repoVersion(t)
	if body["version"] != want {
		t.Fatalf("B31: health version=%v, want %v (the Cargo.toml workspace version). "+
			"Update const adminDashboardVersion in admin_dashboard.go, and make sure "+
			"scripts/release/bump-version.mjs covers that file.", body["version"], want)
	}
	if strings.TrimSpace(want) == "" {
		t.Fatal("B31: resolved an empty repo version")
	}
}

// ── Admin renew stale-snapshot / tenant-lock ────────────────────────
//
// handleAdminRenew fetched the latest subscription with no tenant lock
// and saved the whole record with status forced to "active". A pause
// (or resume/renewal) landing between fetch and save was overwritten:
// a paused subscription silently became active again with its pause
// window still set, destroying the freeze credit resume would pay
// out, and a renewed expiry was rewound to the stale snapshot + days.
// The tenant-facing renew/pause/resume paths all hold tenantLocks;
// admin renew must serialize on the same lock, fetch fresh under it,
// and refuse states renew does not permit (paused/revoked — revival
// is grant-subscription's job, unpausing is resume's).

func TestAdminRenew_RefusesPausedOrRevokedSubscription(t *testing.T) {
	for _, status := range []string{"paused", "revoked"} {
		t.Run(status, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			tenantID, _ := seedDashboardTenant(t, app, "renew-"+status+"@test.com")
			t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

			subs, err := app.FindRecordsByFilter("subscriptions",
				"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
			if err != nil || len(subs) == 0 {
				t.Fatalf("seed sub lookup: %v", err)
			}
			subs[0].Set("status", status)
			if status == "paused" {
				subs[0].Set("paused_at", time.Now().UTC().AddDate(0, -1, 0).Format(time.RFC3339))
				subs[0].Set("paused_until", time.Now().UTC().AddDate(0, 1, 0).Format(time.RFC3339))
			}
			if err := app.Save(subs[0]); err != nil {
				t.Fatalf("set sub %s: %v", status, err)
			}
			seededExpiry := subs[0].GetDateTime("expires_at").Time()

			rec := doJSON(mux, http.MethodPost,
				"/api/v1/admin/tenants/"+tenantID+"/renew",
				"Bearer secret-admin-key", `{"days": 30}`)
			if rec.Code != http.StatusConflict {
				t.Fatalf("admin renew of %s sub: expected 409, got %d: %s",
					status, rec.Code, rec.Body.String())
			}

			got, err := app.FindRecordById("subscriptions", subs[0].Id)
			if err != nil {
				t.Fatalf("reload sub: %v", err)
			}
			if got.GetString("status") != status {
				t.Errorf("status = %q, want %q (renew must not resurrect)", got.GetString("status"), status)
			}
			if exp := got.GetDateTime("expires_at").Time(); !exp.Equal(seededExpiry) {
				t.Errorf("expires_at = %s, want unchanged %s", exp.Format(time.RFC3339), seededExpiry.Format(time.RFC3339))
			}
			if status == "paused" && got.GetDateTime("paused_until").Time().IsZero() {
				t.Errorf("paused_until cleared by refused renew")
			}
		})
	}
}

func TestAdminRenew_SerializesOnTenantLockAndExtendsFreshExpiry(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "renew-lock@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	// Hold the per-tenant lock the way a concurrent tenant
	// renew/pause/resume does. Admin renew must wait for it, then
	// extend the expiry that landed meanwhile — not the stale
	// seeded snapshot.
	unlock := tenantLocks.lock(tenantID)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodPost,
			"/api/v1/admin/tenants/"+tenantID+"/renew",
			"Bearer secret-admin-key", `{"days": 30}`)
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("admin renew completed (%d: %s) while tenant lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// A renewal lands under the lock: expiry moves a year past the
	// seeded snapshot.
	freshExpiry := futureSeedExpiry().AddDate(1, 0, 0)
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
	if err != nil || len(subs) == 0 {
		unlock()
		t.Fatalf("seed sub lookup: %v", err)
	}
	subs[0].Set("expires_at", freshExpiry.Format(time.RFC3339))
	if err := app.Save(subs[0]); err != nil {
		unlock()
		t.Fatalf("land renewal: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", r.code, r.body)
		}
		var body map[string]any
		if err := json.Unmarshal([]byte(r.body), &body); err != nil {
			t.Fatalf("bad JSON: %v", err)
		}
		wantExpiry := freshExpiry.Add(30 * 24 * time.Hour).Format(time.RFC3339)
		if body["expires_at"] != wantExpiry {
			t.Fatalf("expires_at = %v, want %s (fresh expiry + 30d, not stale snapshot)", body["expires_at"], wantExpiry)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("admin renew did not complete after tenant lock released")
	}
}

// ── Tier-override stale snapshot / resurrection ──────────────────────
// Same shape as admin renew above: tier-override fetched the latest
// subscription outside tenantLocks, forced status="active", and saved
// the whole record — a concurrent pause/renewal/revocation between
// fetch and save was overwritten by the stale snapshot, and even
// without concurrency a paused sub lost its freeze credit and a
// revoked sub came back active.

func TestAdminTierOverride_RefusesPausedRevokedExpiredOrGracePeriodSubscription(t *testing.T) {
	for _, status := range []string{"paused", "revoked", "expired", "grace_period"} {
		t.Run(status, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			tenantID, _ := seedDashboardTenant(t, app, "override-"+status+"@test.com")
			t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

			subs, err := app.FindRecordsByFilter("subscriptions",
				"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
			if err != nil || len(subs) == 0 {
				t.Fatalf("seed sub lookup: %v", err)
			}
			subs[0].Set("status", status)
			if status == "expired" || status == "grace_period" {
				// A lapsed period: expiry in the past, inside what
				// would be the new tier grace window if the override
				// flipped the row back to active and re-signed it.
				subs[0].Set("expires_at", time.Now().UTC().AddDate(0, 0, -12).Format(time.RFC3339))
				subs[0].Set("grace_until", time.Now().UTC().AddDate(0, 0, 2).Format(time.RFC3339))
			}
			if status == "paused" {
				subs[0].Set("paused_at", time.Now().UTC().AddDate(0, -1, 0).Format(time.RFC3339))
				subs[0].Set("paused_until", time.Now().UTC().AddDate(0, 1, 0).Format(time.RFC3339))
			}
			if err := app.Save(subs[0]); err != nil {
				t.Fatalf("set sub %s: %v", status, err)
			}
			signedBefore := subs[0].GetString("signed_payload")

			rec := doJSON(mux, http.MethodPost,
				"/api/v1/admin/tenants/"+tenantID+"/tier-override",
				"Bearer secret-admin-key", `{"tier_key":"premium","reason":"probe"}`)
			if rec.Code != http.StatusConflict {
				t.Fatalf("tier-override of %s sub: expected 409, got %d: %s",
					status, rec.Code, rec.Body.String())
			}

			got, err := app.FindRecordById("subscriptions", subs[0].Id)
			if err != nil {
				t.Fatalf("reload sub: %v", err)
			}
			if got.GetString("status") != status {
				t.Errorf("status = %q, want %q (override must not resurrect)", got.GetString("status"), status)
			}
			if got.GetString("signed_payload") != signedBefore {
				t.Errorf("signed_payload re-signed by refused override")
			}
			if got.GetString("tier_key") != "pro" {
				t.Errorf("tier_key = %q, want unchanged pro", got.GetString("tier_key"))
			}
			if status == "paused" && got.GetDateTime("paused_until").Time().IsZero() {
				t.Errorf("paused_until cleared by refused override")
			}
		})
	}
}

// Active-but-lapsed: nothing flips an active row to expired at
// expires_at (pause.go errPauseSubscriptionExpired, the expired_active
// state), so the date, not the status string, decides. Re-signing a
// lapsed pro row as premium/enterprise would move the client grace
// deadline (expires_at + new tier offline grace, 30/60d vs pro 14d)
// and resurrect an unpaid period at the higher quotas, exactly the
// expired/grace_period shape refused above.
func TestAdminTierOverride_RefusesActiveButLapsedSubscription(t *testing.T) {
	now := time.Now().UTC()
	for _, tc := range []struct{ name, expires, grace string }{
		{"within_old_grace", now.AddDate(0, 0, -12).Format(time.RFC3339), now.AddDate(0, 0, 2).Format(time.RFC3339)},
		{"beyond_old_grace", "2026-11-01T00:00:00Z", "2026-11-15T00:00:00Z"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			tenantID, _ := seedDashboardTenant(t, app, "override-active-lapsed-"+tc.name+"@test.com")
			t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

			subs, err := app.FindRecordsByFilter("subscriptions",
				"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
			if err != nil || len(subs) == 0 {
				t.Fatalf("seed sub lookup: %v", err)
			}
			if subs[0].GetString("status") != "active" {
				t.Fatalf("seed status = %q, want active", subs[0].GetString("status"))
			}
			subs[0].Set("expires_at", tc.expires)
			subs[0].Set("grace_until", tc.grace)
			if err := app.Save(subs[0]); err != nil {
				t.Fatalf("lapse sub: %v", err)
			}
			signedBefore := subs[0].GetString("signed_payload")

			rec := doJSON(mux, http.MethodPost,
				"/api/v1/admin/tenants/"+tenantID+"/tier-override",
				"Bearer secret-admin-key", "{\"tier_key\":\"enterprise\",\"reason\":\"probe\"}")
			if rec.Code != http.StatusConflict {
				t.Fatalf("tier-override of active-but-lapsed sub: expected 409, got %d: %s",
					rec.Code, rec.Body.String())
			}

			got, err := app.FindRecordById("subscriptions", subs[0].Id)
			if err != nil {
				t.Fatalf("reload sub: %v", err)
			}
			if got.GetString("status") != "active" || got.GetString("tier_key") != "pro" {
				t.Errorf("status/tier = %q/%q, want unchanged active/pro",
					got.GetString("status"), got.GetString("tier_key"))
			}
			if got.GetString("signed_payload") != signedBefore {
				t.Errorf("signed_payload re-signed by refused override")
			}
		})
	}
}

// Unknown/future status strings must fail closed, not fall through
// the refusal switch: the switch named only the four known non-active
// statuses, so a row carrying any other status (a future schema value
// such as "suspended"/"canceled", a legacy/imported row, or an empty
// status) with a future expires_at was forced back to "active" and
// re-signed at the new tier -- the same resurrection the expired/
// grace_period/active-but-lapsed refusals above close, reached by
// spelling. The renew twin had the same hole and additionally
// extended expires_at. Pause/resume (pause.go/resume.go default arms)
// and mapPaddleStatus already fail closed on unknown statuses; these
// two admin paths now match. The unknown status is written by direct
// SQL because the PocketBase select field would refuse it on Save --
// exactly the future-schema/legacy-row shape the guard exists for.
func TestAdminTierOverrideAndRenew_RefuseUnknownSubscriptionStatus(t *testing.T) {
	for _, tc := range []struct{ name, status string }{
		{"suspended", "suspended"},
		{"canceled", "canceled"},
		{"empty", ""},
	} {
		for _, action := range []string{"tier-override", "renew"} {
			t.Run(tc.name+"/"+action, func(t *testing.T) {
				app, mux := dashboardMux(t)
				defer app.Cleanup()
				tenantID, _ := seedDashboardTenant(t, app, "override-unknown-"+tc.name+"-"+action+"@test.com")
				t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

				subs, err := app.FindRecordsByFilter("subscriptions",
					"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
				if err != nil || len(subs) == 0 {
					t.Fatalf("seed sub lookup: %v", err)
				}
				// Seeded expiry (a year out) is in the future, so the
				// active-but-lapsed date check cannot mask the status
				// fallthrough under test.
				if _, err := app.DB().NewQuery(
					"UPDATE subscriptions SET status = {:status} WHERE id = {:id}",
				).Bind(map[string]any{"status": tc.status, "id": subs[0].Id}).Execute(); err != nil {
					t.Fatalf("write unknown status %q: %v", tc.status, err)
				}
				signedBefore := subs[0].GetString("signed_payload")
				expiresBefore := subs[0].GetDateTime("expires_at").Time()

				body := `{"tier_key":"premium","reason":"probe"}`
				if action == "renew" {
					body = `{"days": 30}`
				}
				rec := doJSON(mux, http.MethodPost,
					"/api/v1/admin/tenants/"+tenantID+"/"+action,
					"Bearer secret-admin-key", body)
				if rec.Code != http.StatusConflict {
					t.Fatalf("%s of unknown-status (%q) sub: expected 409, got %d: %s",
						action, tc.status, rec.Code, rec.Body.String())
				}

				got, err := app.FindRecordById("subscriptions", subs[0].Id)
				if err != nil {
					t.Fatalf("reload sub: %v", err)
				}
				if got.GetString("status") != tc.status {
					t.Errorf("status = %q, want unchanged %q (must not resurrect to active)",
						got.GetString("status"), tc.status)
				}
				if got.GetString("tier_key") != "pro" {
					t.Errorf("tier_key = %q, want unchanged pro", got.GetString("tier_key"))
				}
				if !got.GetDateTime("expires_at").Time().Equal(expiresBefore) {
					t.Errorf("expires_at = %s, want unchanged %s",
						got.GetDateTime("expires_at").Time(), expiresBefore)
				}
				if got.GetString("signed_payload") != signedBefore {
					t.Errorf("signed_payload re-signed by refused %s", action)
				}
			})
		}
	}
}

func TestAdminTierOverride_SerializesOnTenantLockAndKeepsFreshExpiry(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "override-lock@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	// Hold the per-tenant lock the way a concurrent tenant
	// renew/pause/resume does. Tier-override must wait for it, then
	// apply to the record that landed meanwhile — keeping the fresh
	// expiry, not rewinding to the stale seeded snapshot.
	unlock := tenantLocks.lock(tenantID)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodPost,
			"/api/v1/admin/tenants/"+tenantID+"/tier-override",
			"Bearer secret-admin-key", `{"tier_key":"premium","reason":"probe"}`)
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("tier-override completed (%d: %s) while tenant lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// A renewal lands under the lock: expiry moves a year past the
	// seeded snapshot.
	freshExpiry := futureSeedExpiry().AddDate(1, 0, 0)
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
	if err != nil || len(subs) == 0 {
		unlock()
		t.Fatalf("seed sub lookup: %v", err)
	}
	subs[0].Set("expires_at", freshExpiry.Format(time.RFC3339))
	if err := app.Save(subs[0]); err != nil {
		unlock()
		t.Fatalf("land renewal: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", r.code, r.body)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("tier-override did not complete after tenant lock released")
	}

	got, err := app.FindRecordById("subscriptions", subs[0].Id)
	if err != nil {
		t.Fatalf("reload sub: %v", err)
	}
	if got.GetString("tier_key") != "premium" {
		t.Errorf("tier_key = %q, want premium", got.GetString("tier_key"))
	}
	if exp := got.GetDateTime("expires_at").Time(); !exp.Equal(freshExpiry) {
		t.Errorf("expires_at = %s, want %s (fresh renewal kept, not stale snapshot)",
			exp.Format(time.RFC3339), freshExpiry.Format(time.RFC3339))
	}
}
