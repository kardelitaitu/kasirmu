package main

// Tests for the admin dashboard stats endpoint (admin_stats.go) — bug hunt
// round 6. B25: the FX cache pinned a transient upstream failure to the
// 16000 fallback for the full 1-hour success TTL. (B26 was investigated
// and dropped — see the warning note at the bottom of this file.)

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// ── B25: FX negative cache ───────────────────────────────────────────

func resetFxCacheForTest() {
	fxCacheMu.Lock()
	defer fxCacheMu.Unlock()
	fxCache = nil
}

func TestGetFxRateFailureIsNotPinnedToSuccessTTL(t *testing.T) {
	resetFxCacheForTest()
	defer resetFxCacheForTest()
	origFetcher, origRetry := fxFetcher, fxRetryTTL
	defer func() { fxFetcher, fxRetryTTL = origFetcher, origRetry }()

	// Negative-cache TTL made observable: a failed fetch must be retried
	// after fxRetryTTL (short), NOT after fxCacheTTL (1 hour). The test
	// sets it negative so the very next call re-fetches deterministically.
	fxRetryTTL = -time.Second

	// First call: upstream down → fallback 16000, live=false.
	fxFetcher = func() (float64, bool) { return 0, false }
	rate, _, live := getFxRate()
	if rate != 16000 || live {
		t.Fatalf("expected fallback 16000/live=false, got rate=%v live=%v", rate, live)
	}

	// Upstream recovers immediately. B25: the old code cached the failure
	// with the SAME 1h TTL as a success, so this call returned the stale
	// fallback for an hour — the dashboard showed a wrong rate the whole
	// time (IDR conversions ~3% off) even though the API was healthy.
	fxFetcher = func() (float64, bool) { return 17123.45, true }
	rate, _, live = getFxRate()
	if !live || rate != 17123.45 {
		t.Fatalf("B25: failure pinned to success TTL — got rate=%v live=%v, want live 17123.45", rate, live)
	}
}

func TestGetFxRateSuccessCachedForTTL(t *testing.T) {
	resetFxCacheForTest()
	defer resetFxCacheForTest()
	origFetcher := fxFetcher
	defer func() { fxFetcher = origFetcher }()

	calls := 0
	fxFetcher = func() (float64, bool) { calls++; return 16500, true }
	if rate, _, live := getFxRate(); rate != 16500 || !live {
		t.Fatalf("live fetch expected, got rate=%v live=%v", rate, live)
	}
	getFxRate()
	if calls != 1 {
		t.Fatalf("success must cache for fxCacheTTL: fetcher called %d times, want 1", calls)
	}
}

// ── B32: top subscribers renewal is a raw PocketBase datetime ────────

func TestAdminStatsB32_TopSubsRenewalIsCleanDate(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "stats-b32@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	var body struct {
		TopSubscribers []struct {
			Email   string `json:"email"`
			Renewal string `json:"renewal"`
		} `json:"topSubscribers"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if len(body.TopSubscribers) == 0 {
		t.Fatal("expected the seeded pro subscription in topSubscribers")
	}
	// recentSignups/expiringSoon render as 2006-01-02; the renewal column
	// used GetString("expires_at") and leaked the raw PocketBase format
	// (PocketBase storage form) into the dashboard table.
	for _, ts := range body.TopSubscribers {
		if ts.Renewal == "" {
			continue // no expiry — empty is fine
		}
		if _, err := time.Parse("2006-01-02", ts.Renewal); err != nil {
			t.Fatalf("B32: renewal=%q is not a clean 2006-01-02 date", ts.Renewal)
		}
	}
}

// ── B26 (DROPPED hypothesis, kept as a warning) ──────────────────────
//
// Round-6 first read the revenue merge as "IDR-only months collapse to
// $0" and test-driven a fix that added realIdr/fxRate to realUsd. The
// pre-existing TestAdminStats_RealRevenue (revenue_events_test.go) then
// FAILED — and it was right: revenue_events.go stores BOTH currencies of
// every payment (native amount + FX-converted counterpart at write time),
// so amount_usd already includes Midtrans IDR revenue. Adding idr/fx
// double-counts every payment. Hypothesis dropped, merge reverted.
// Lesson: check the WRITER's data model before "fixing" a reader.

// ── #4 needsAttention panel ──────────────────────────────────────────
func TestAdminStats_NeedsAttention(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	tenantID, _ := seedDashboardTenant(t, app, "attention@test.com")
	// The seed created an ACTIVE pro subscription. Flip it to grace_period
	// so the needs-attention scan finds it.
	subs, _ := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 1, 0, map[string]any{"tid": tenantID})
	if len(subs) == 0 {
		t.Fatal("expected the seeded subscription")
	}
	sub := subs[0]
	sub.Set("status", "grace_period")
	sub.Set("grace_until", time.Now().Add(7*24*time.Hour).Format(time.RFC3339))
	sub.Set("expires_at", time.Now().Add(-1*24*time.Hour).Format(time.RFC3339))
	if err := app.Save(sub); err != nil {
		t.Fatalf("flip to grace_period: %v", err)
	}

	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	var body struct {
		NeedsAttention []struct {
			Type  string `json:"type"`
			Email string `json:"email"`
			Tier  string `json:"tier"`
		} `json:"needsAttention"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	var found bool
	for _, item := range body.NeedsAttention {
		if item.Type == "grace_period" && item.Email == "attention@test.com" && item.Tier == "pro" {
			found = true
		}
	}
	if !found {
		t.Errorf("expected a grace_period needs-attention item for attention@test.com, got %+v", body.NeedsAttention)
	}
}

// ── #6 trial→paid funnel test ────────────────────────────────────────

func TestAdminStats_TrialFunnel(t *testing.T) {
	resetProviderRevenueCache()
	resetRateLimiters()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	tenantID, _ := seedDashboardTenant(t, app, "funnel@test.com")

	// Seed a trial_registration row.
	col, _ := app.FindCollectionByNameOrId("trial_registrations")
	trial := core.NewRecord(col)
	trial.Set("hardware_fingerprint", "fp-funnel-001")
	trial.Set("first_seen_at", time.Now().UTC().Format(time.RFC3339))
	trial.Set("trial_expires_at", time.Now().UTC().Add(7*24*time.Hour).Format(time.RFC3339))
	trial.Set("platform", "windows")
	trial.Set("app_version", "0.0.35")
	if err := app.Save(trial); err != nil {
		t.Fatalf("save trial registration: %v", err)
	}

	// The seeded subscription from seedDashboardTenant is active with tier_key=pro.
	// Set payment_provider to paddle so it counts as a paid conversion.
	subs, _ := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 1, 0, map[string]any{"tid": tenantID})
	if len(subs) > 0 {
		subs[0].Set("payment_provider", "paddle")
		subs[0].Set("starts_at", time.Now().UTC().Format(time.RFC3339))
		if err := app.Save(subs[0]); err != nil {
			t.Fatalf("set payment_provider: %v", err)
		}
	}

	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	var body struct {
		TrialFunnel []struct {
			Month  string `json:"month"`
			Trials int    `json:"trials"`
			Paid   int    `json:"paid"`
		} `json:"trialFunnel"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if len(body.TrialFunnel) != 12 {
		t.Fatalf("expected 12 funnel months, got %d", len(body.TrialFunnel))
	}
	curKey := time.Now().UTC().Format("2006-01")
	var found bool
	for _, f := range body.TrialFunnel {
		if f.Month == curKey {
			found = true
			if f.Trials < 1 {
				t.Errorf("current month trials = %d, want >= 1", f.Trials)
			}
			if f.Paid < 1 {
				t.Errorf("current month paid = %d, want >= 1", f.Paid)
			}
			break
		}
	}
	if !found {
		t.Errorf("current month %q not found in funnel", curKey)
	}
}

// ── Per-market price maps (saas-3 billing, owner go D95) ────────────

func TestAdminStats_MarketPriceMapRoutesLocalAndKeepsUsdFallback(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	idrTenant, _ := seedDashboardTenant(t, app, "market-idr@test.com")
	seedDashboardTenant(t, app, "market-usd@test.com")

	// The IDR tenant's charging currency is provider-verified via its
	// revenue event (the subscriptions collection carries no market field).
	revCol, _ := app.FindCollectionByNameOrId("revenue_events")
	rev := core.NewRecord(revCol)
	rev.Set("event_id", "evt-market-idr")
	rev.Set("provider", "midtrans")
	rev.Set("tenant_id", idrTenant)
	rev.Set("currency", "IDR")
	rev.Set("amount_idr", 149000)
	if err := app.Save(rev); err != nil {
		t.Fatalf("save revenue event: %v", err)
	}

	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("PRICE_TIERS_IDR", "pro=149900")

	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	var body struct {
		Kpis struct {
			MrrUsd      float64 `json:"mrrUsd"`
			MrrByMarket map[string]struct {
				Currency    string  `json:"currency"`
				Subscribers int     `json:"subscribers"`
				MrrLocal    float64 `json:"mrrLocal"`
			} `json:"mrrByMarket"`
			MarketPriceErrors map[string]string `json:"marketPriceErrors"`
		} `json:"kpis"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	// The IDR sub is priced at the operator's local 149900, NOT the USD
	// fallback (9.99) — and it must not ALSO appear in mrrUsd.
	if len(body.Kpis.MrrByMarket) != 1 {
		t.Fatalf("expected exactly 1 market, got %d: %v", len(body.Kpis.MrrByMarket), body.Kpis.MrrByMarket)
	}
	idr, ok := body.Kpis.MrrByMarket["IDR"]
	if !ok || idr.Subscribers != 1 || idr.MrrLocal != 149900 {
		t.Fatalf("expected IDR market 1 subscriber at 149900 local, got %+v (have %v)", idr, body.Kpis.MrrByMarket)
	}
	if body.Kpis.MrrUsd != 9.99 {
		t.Errorf("mrrUsd must count only the USD-fallback sub, got %v want 9.99", body.Kpis.MrrUsd)
	}
	if len(body.Kpis.MarketPriceErrors) != 0 {
		t.Errorf("expected no market price errors, got %v", body.Kpis.MarketPriceErrors)
	}
}

func TestAdminStats_UsdFallbackUnchangedWithoutMarketMaps(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "fallback-a@test.com")
	seedDashboardTenant(t, app, "fallback-b@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	// Deliberately NO PRICE_TIERS_* env: every sub stays on the USD path.
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	var body struct {
		Kpis struct {
			MrrUsd      float64        `json:"mrrUsd"`
			MrrByMarket map[string]any `json:"mrrByMarket"`
		} `json:"kpis"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if body.Kpis.MrrUsd != 19.98 {
		t.Errorf("two pro subs on the USD path = 19.98, got %v", body.Kpis.MrrUsd)
	}
	if len(body.Kpis.MrrByMarket) != 0 {
		t.Errorf("no market maps configured — mrrByMarket must be empty, got %v", body.Kpis.MrrByMarket)
	}
}

func TestAdminStats_MalformedMarketVarSkippedNotFatal(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "malformed@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("PRICE_TIERS_IDR", "pro=notanumber")
	// A broken market var must NOT boot-fail or zero out the stats (the
	// additive-optional contract, the inverse of the per-PROVIDER maps):
	// the sub falls back to USD and the parse error is reported.
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	var body struct {
		Kpis struct {
			MrrUsd            float64           `json:"mrrUsd"`
			MarketPriceErrors map[string]string `json:"marketPriceErrors"`
		} `json:"kpis"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if body.Kpis.MrrUsd != 9.99 {
		t.Errorf("broken market map must fall back to USD, got %v want 9.99", body.Kpis.MrrUsd)
	}
	if !strings.Contains(body.Kpis.MarketPriceErrors["IDR"], "PRICE_TIERS_IDR") {
		t.Errorf("expected the IDR parse error to surface, got %v", body.Kpis.MarketPriceErrors)
	}
}

// ── Needs-attention: ADR #57 §2.4 categories ────────────────────────

// The panel and the daily email are two views of ONE rule, so these tests assert
// the panel surfaces the same conditions the scanner alerts on. They build the
// condition in server-held tables, exactly as the scanner tests do.

// fetchNeedsAttention returns the panel items from the live stats endpoint.
func fetchNeedsAttention(t *testing.T, mux http.Handler, adminKey string) []struct {
	Type   string `json:"type"`
	Email  string `json:"email"`
	Detail string `json:"detail"`
	At     string `json:"at"`
} {
	t.Helper()
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", "Bearer "+adminKey, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("stats endpoint returned %d: %s", rec.Code, rec.Body.String())
	}
	var body struct {
		NeedsAttention []struct {
			Type   string `json:"type"`
			Email  string `json:"email"`
			Detail string `json:"detail"`
			At     string `json:"at"`
		} `json:"needsAttention"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	return body.NeedsAttention
}

func TestAdminStats_ShowsABuildIntegrityMismatch(t *testing.T) {
	// A re-signed APK must reach the panel, not only the daily email: the panel is
	// the surface an operator triaging accounts already has open.
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenant := seedLifecycleTenant(t, app, "panelintegrity@test.com", "active")
	seedIntegrityReport(t, app, tenant.Id, "panel-dev-1", buildVerdictMismatch, time.Now().UTC())

	items := fetchNeedsAttention(t, mux, "secret-admin-key")
	found := false
	for _, it := range items {
		if it.Type == "integrity_mismatch" && it.Email == "panelintegrity@test.com" {
			found = true
			if !strings.Contains(it.Detail, "device") {
				t.Errorf("detail should count devices, got %q", it.Detail)
			}
		}
	}
	if !found {
		t.Errorf("expected an integrity_mismatch panel item, got %+v", items)
	}
}

func TestAdminStats_ShowsAPersistentUnknownAsADistinctType(t *testing.T) {
	// §Q4: a persistent `unknown` is NOT the same finding as a mismatch. If the
	// panel collapsed them, a serialization bug would read as an attack.
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenant := seedLifecycleTenant(t, app, "panelunknown@test.com", "active")
	now := time.Now().UTC()
	for i := 0; i < buildIntegrityUnknownThreshold; i++ {
		seedIntegrityReport(t, app, tenant.Id, "panel-dev-2", buildVerdictUnknown, now.Add(-time.Duration(i)*time.Hour))
	}

	items := fetchNeedsAttention(t, mux, "secret-admin-key")
	found := false
	for _, it := range items {
		if it.Type == "integrity_unknown_persistent" && it.Email == "panelunknown@test.com" {
			found = true
		}
		if it.Type == "integrity_mismatch" && it.Email == "panelunknown@test.com" {
			t.Error("a persistent unknown must not be reported as a mismatch")
		}
	}
	if !found {
		t.Errorf("expected an integrity_unknown_persistent panel item, got %+v", items)
	}
}

func TestAdminStats_ShowsATenantOverTheDeviceQuota(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenant := seedLifecycleTenant(t, app, "panelquota@test.com", "active")
	seedSubscriptionWithLimits(t, app, tenant.Id, "pro", "active", 1, 1, "[]")
	seedQuotaMachine(t, app, tenant.Id, quotaDevA, false)
	seedQuotaMachine(t, app, tenant.Id, quotaDevB, false)

	items := fetchNeedsAttention(t, mux, "secret-admin-key")
	found := false
	for _, it := range items {
		if it.Type == "pos_over_quota" && it.Email == "panelquota@test.com" {
			found = true
			if !strings.Contains(it.Detail, "cap 1") {
				t.Errorf("detail should name the cap, got %q", it.Detail)
			}
		}
	}
	if !found {
		t.Errorf("expected a pos_over_quota panel item, got %+v", items)
	}
}

func TestAdminStats_ACleanTenantProducesNoIntegrityItems(t *testing.T) {
	// The negative case the other three cannot give: no condition, no row. A
	// detector that always fires would pass every positive test above.
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenant := seedLifecycleTenant(t, app, "panelclean@test.com", "active")
	seedSubscriptionWithLimits(t, app, tenant.Id, "pro", "active", 1, 5, "[]")
	seedQuotaMachine(t, app, tenant.Id, quotaDevA, false)

	items := fetchNeedsAttention(t, mux, "secret-admin-key")
	for _, it := range items {
		if strings.HasPrefix(it.Type, "integrity_") || it.Type == "pos_over_quota" {
			if it.Email == "panelclean@test.com" {
				t.Errorf("a clean tenant must produce no ADR #57 item, got %+v", it)
			}
		}
	}

	_ = tenant
}

func TestFetchFxRateLiveRefusesUntrustworthyResponses(t *testing.T) {
	// The fetched rate is persisted into revenue_events /
	// revenue_adjustments conversions (amount_idr / amount_usd) and
	// drives admin money figures, so a forged, error-status, or
	// absurd rate is a money bug, not a display glitch: it must fall
	// back (0, false) instead of being trusted as live.
	cases := []struct {
		name   string
		status int
		body   string
	}{
		{"error status with plausible rates", http.StatusInternalServerError, `{"result":"success","base_code":"USD","rates":{"IDR":16500}}`},
		{"result error", http.StatusOK, `{"result":"error","error-type":"quota-reached","rates":{"IDR":16500}}`},
		{"wrong base currency", http.StatusOK, `{"result":"success","base_code":"EUR","rates":{"IDR":18000}}`},
		{"negative rate", http.StatusOK, `{"result":"success","base_code":"USD","rates":{"IDR":-16500}}`},
		{"absurd rate", http.StatusOK, `{"result":"success","base_code":"USD","rates":{"IDR":1e12}}`},
		{"near-zero rate", http.StatusOK, `{"result":"success","base_code":"USD","rates":{"IDR":0.0001}}`},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				w.Header().Set("Content-Type", "application/json")
				w.WriteHeader(tc.status)
				_, _ = w.Write([]byte(tc.body))
			}))
			defer srv.Close()
			orig := fxRateURL
			fxRateURL = srv.URL
			defer func() { fxRateURL = orig }()

			if rate, live := fetchFxRateLive(); live || rate != 0 {
				t.Errorf("untrustworthy FX response trusted as live: rate=%v live=%v, want fallback", rate, live)
			}
		})
	}
}

func TestFetchFxRateLiveDoesNotFollowRedirect(t *testing.T) {
	// A redirect would let whatever origin the Location header names
	// mint the rate that gets persisted into revenue conversions.
	var targetHits int
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		targetHits++
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"result":"success","base_code":"USD","rates":{"IDR":1}}`))
	}))
	defer target.Close()
	redirector := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+"/v6/latest/USD", http.StatusTemporaryRedirect)
	}))
	defer redirector.Close()

	orig := fxRateURL
	fxRateURL = redirector.URL
	defer func() { fxRateURL = orig }()

	if rate, live := fetchFxRateLive(); live || rate != 0 {
		t.Errorf("redirected FX response trusted as live: rate=%v live=%v, want fallback", rate, live)
	}
	if targetHits != 0 {
		t.Errorf("redirect target was contacted %d time(s)", targetHits)
	}
}

func TestFetchFxRateLiveAcceptsSaneRate(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"result":"success","base_code":"USD","rates":{"IDR":16543.21}}`))
	}))
	defer srv.Close()
	orig := fxRateURL
	fxRateURL = srv.URL
	defer func() { fxRateURL = orig }()

	if rate, live := fetchFxRateLive(); !live || rate != 16543.21 {
		t.Errorf("sane FX response refused: rate=%v live=%v, want 16543.21/live", rate, live)
	}
}

// ── Trend window month keys ──────────────────────────────────────────

// The 12-month trend window must end at the current UTC month (the month
// the provider ledger buckets into), even when the server's local month
// has already rolled over, and must stay 12 consecutive months even when
// now is the 31st (AddDate from Mar 31 used to normalize February away,
// duplicating March in the window).
func TestTrendMonthKeysUTCBoundary(t *testing.T) {
	wib := time.FixedZone("WIB", 7*60*60)
	cases := []struct {
		name string
		now  time.Time
		want string
	}{
		{
			// 2027-01-01 03:00 WIB = 2026-12-31 20:00 UTC: the window
			// still ends at 2026-12, matching the ledger buckets.
			"wib new year, utc still december",
			time.Date(2027, 1, 1, 3, 0, 0, 0, wib), // fixed-date: timezone month-boundary input
			"2026-01,2026-02,2026-03,2026-04,2026-05,2026-06,2026-07,2026-08,2026-09,2026-10,2026-11,2026-12",
		},
		{
			"march 31 keeps february",
			time.Date(2026, 3, 31, 12, 0, 0, 0, time.UTC),
			"2025-04,2025-05,2025-06,2025-07,2025-08,2025-09,2025-10,2025-11,2025-12,2026-01,2026-02,2026-03",
		},
	}
	for _, tc := range cases {
		if got := strings.Join(trendMonthKeys(tc.now), ","); got != tc.want {
			t.Errorf("%s: trendMonthKeys(%v) = %q, want %q", tc.name, tc.now, got, tc.want)
		}
	}
}
