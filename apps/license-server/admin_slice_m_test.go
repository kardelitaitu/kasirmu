package main

// Slice M (Go coverage wave 3): admin tenant lifecycle, stats, dashboard,
// enterprise codes and license addons.
//
// Bug pins first: trialToPaidRate queried a subscriptions.is_trial column
// production does not have (the trial marker lives in the signed payload,
// as slice H established for the email scanner), so the rate was silently
// always zero. The remaining cases are refusal/bounds and fault-injection
// paths: a failed save/lookup must answer 500 and write nothing (or roll
// the erasure cascade back), never a false success.

import (
	"crypto/rsa"
	"encoding/json"
	"fmt"
	"math/big"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
	"unicode/utf8"

	"github.com/pocketbase/dbx"
	"github.com/pocketbase/pocketbase/core"
)

const sliceMAdmin = "Bearer secret-admin-key"

// sliceMFaultApp extends the fail-closed fault injection with save,
// collection-lookup and Nth-query faults. RunInTransaction rewraps the
// transactional app so faults also fire inside the erasure cascade.
type sliceMFaultApp struct {
	core.App
	failQuery      string
	failQueryAt    int // 0 = every matching query; N = only the Nth
	queryCount     int
	failDelete     string
	failSave       string
	failCollection string
}

func (a *sliceMFaultApp) wrap(txApp core.App) *sliceMFaultApp {
	return &sliceMFaultApp{
		App: txApp, failQuery: a.failQuery, failQueryAt: a.failQueryAt,
		failDelete: a.failDelete, failSave: a.failSave,
		failCollection: a.failCollection,
	}
}

func (a *sliceMFaultApp) RunInTransaction(fn func(txApp core.App) error) error {
	return a.App.RunInTransaction(func(txApp core.App) error {
		return fn(a.wrap(txApp))
	})
}

func (a *sliceMFaultApp) FindRecordsByFilter(
	collectionModelOrIdentifier any, filter, sort string, limit, offset int,
	params ...dbx.Params,
) ([]*core.Record, error) {
	if a.failQuery != "" && collectionName(collectionModelOrIdentifier) == a.failQuery {
		a.queryCount++
		if a.failQueryAt == 0 || a.queryCount == a.failQueryAt {
			return nil, errInjectedFault
		}
	}
	return a.App.FindRecordsByFilter(collectionModelOrIdentifier, filter, sort, limit, offset, params...)
}

func (a *sliceMFaultApp) FindFirstRecordByData(collectionModelOrIdentifier any, key string, value any) (*core.Record, error) {
	if a.failQuery != "" && collectionName(collectionModelOrIdentifier) == a.failQuery {
		return nil, errInjectedFault
	}
	return a.App.FindFirstRecordByData(collectionModelOrIdentifier, key, value)
}

func (a *sliceMFaultApp) FindCollectionByNameOrId(nameOrId string) (*core.Collection, error) {
	if a.failCollection != "" && nameOrId == a.failCollection {
		return nil, errInjectedFault
	}
	return a.App.FindCollectionByNameOrId(nameOrId)
}

func (a *sliceMFaultApp) Save(model core.Model) error {
	if a.failSave != "" {
		if rec, ok := model.(*core.Record); ok && rec != nil && rec.Collection() != nil &&
			rec.Collection().Name == a.failSave {
			return errInjectedFault
		}
	}
	return a.App.Save(model)
}

func (a *sliceMFaultApp) Delete(model core.Model) error {
	if a.failDelete != "" {
		if rec, ok := model.(*core.Record); ok && rec != nil && rec.Collection() != nil &&
			rec.Collection().Name == a.failDelete {
			return errInjectedFault
		}
	}
	return a.App.Delete(model)
}

// sliceMEvent builds a routed-style RequestEvent for direct handler calls.
func sliceMEvent(app core.App, method, path, auth, body string) (*core.RequestEvent, *httptest.ResponseRecorder) {
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	if auth != "" {
		req.Header.Set("Authorization", auth)
	}
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	e := &core.RequestEvent{App: app}
	e.Request = req
	e.Response = rec
	return e, rec
}

func sliceMRaw(t *testing.T, app core.App, query string, params map[string]any) {
	t.Helper()
	if _, err := app.DB().NewQuery(query).Bind(params).Execute(); err != nil {
		t.Fatalf("raw update %q: %v", query, err)
	}
}

func sliceMSeedSub(t *testing.T, app core.App, tenantID, tier, status, payload, provider string, starts, expires time.Time) *core.Record {
	t.Helper()
	return seedErasureRecord(t, app, "subscriptions", map[string]any{
		"tenant_id": tenantID, "tier_key": tier, "status": status,
		"starts_at": starts.Format(time.RFC3339), "expires_at": expires.Format(time.RFC3339),
		"grace_until":    expires.AddDate(0, 0, 14).Format(time.RFC3339),
		"signed_payload": payload, "signature": "sig", "payment_provider": provider,
	})
}

const sliceMTrialPayload = `{"tier_key":"plus","is_trial":true}`

// ── Bug: trialToPaidRate queried a nonexistent subscriptions.is_trial ──

func TestSliceM_StatsTrialToPaidRateUsesPayloadMarkerPerTenant(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	now := time.Now().UTC()

	// A: trial (expired) then paid — converted. A second trial row must
	// not inflate the denominator: the rate is per tenant.
	a := seedLifecycleTenant(t, app, "trial-a@test.com", "active")
	sliceMSeedSub(t, app, a.Id, "plus", "expired", sliceMTrialPayload, "", now.AddDate(0, -2, 0), now.AddDate(0, -1, 0))
	sliceMSeedSub(t, app, a.Id, "plus", "expired", sliceMTrialPayload, "", now.AddDate(0, -3, 0), now.AddDate(0, -2, 0))
	sliceMSeedSub(t, app, a.Id, "pro", "active", `{}`, "paddle", now.AddDate(0, -1, 0), now.AddDate(1, 0, 0))
	// B: still on the trial itself — an active non-free trial row is NOT
	// a conversion (the old query would have counted it as one).
	b := seedLifecycleTenant(t, app, "trial-b@test.com", "active")
	sliceMSeedSub(t, app, b.Id, "plus", "active", sliceMTrialPayload, "", now, now.AddDate(0, 0, 14))
	// C: paid without ever trialing — in neither side of the rate.
	c := seedLifecycleTenant(t, app, "trial-c@test.com", "active")
	sliceMSeedSub(t, app, c.Id, "pro", "active", `{}`, "midtrans", now, now.AddDate(1, 0, 0))
	// D: enterprise trial converted via a manual grant (paid outside the
	// providers) — still a conversion.
	d := seedLifecycleTenant(t, app, "trial-d@test.com", "active")
	sliceMSeedSub(t, app, d.Id, "enterprise", "expired", `{"tier_key":"enterprise","is_trial":true}`, "", now.AddDate(0, -2, 0), now.AddDate(0, -1, 0))
	sliceMSeedSub(t, app, d.Id, "premium", "active", `{}`, "manual", now, now.AddDate(1, 0, 0))

	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats", sliceMAdmin, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("stats: got %d (%s)", rec.Code, rec.Body.String())
	}
	var body struct {
		Kpis struct {
			TrialToPaidRate float64 `json:"trialToPaidRate"`
		} `json:"kpis"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatal(err)
	}
	// 2 converted (A, D) of 3 trial tenants (A, B, D) = 66.7%.
	if body.Kpis.TrialToPaidRate != 66.7 {
		t.Errorf("trialToPaidRate = %v, want 66.7 (2 of 3 trial tenants converted)", body.Kpis.TrialToPaidRate)
	}
}

// ── Stats: refund-only month, orphan/blank rows, panel cap, FX, counts ──

func TestSliceM_StatsRefundOnlyMonthSurfacesClawbackNotGross(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenant := seedLifecycleTenant(t, app, "refundonly@test.com", "active")
	seedErasureRecord(t, app, "revenue_adjustments", map[string]any{
		"tenant_id": tenant.Id, "event_id": "adj-slicem-1", "provider": "paddle",
		"kind": "refund", "amount_usd": 12.34, "amount_idr": 200000, "currency": "USD",
	})

	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats?refresh=1", sliceMAdmin, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("stats: got %d (%s)", rec.Code, rec.Body.String())
	}
	var body struct {
		Kpis struct {
			MonthlyGrossUsd  float64 `json:"monthlyGrossUsd"`
			MonthlyRefundUsd float64 `json:"monthlyRefundUsd"`
			GrossSource      string  `json:"grossSource"`
		} `json:"kpis"`
		RevenueTrend []struct {
			Month     string  `json:"month"`
			RefundUsd float64 `json:"refundUsd"`
			Source    string  `json:"source"`
		} `json:"revenueTrend"`
		NeedsAttention []struct {
			Type  string `json:"type"`
			Email string `json:"email"`
		} `json:"needsAttention"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatal(err)
	}
	if body.Kpis.MonthlyGrossUsd != 0 || body.Kpis.MonthlyRefundUsd != 12.34 || body.Kpis.GrossSource != "provider" {
		t.Errorf("refund-only KPIs = %+v, want gross 0 refund 12.34 source provider", body.Kpis)
	}
	cur := time.Now().UTC().Format("2006-01")
	foundTrend, foundItem := false, false
	for _, m := range body.RevenueTrend {
		if m.Month == cur && m.RefundUsd == 12.34 && m.Source == "provider" {
			foundTrend = true
		}
	}
	for _, it := range body.NeedsAttention {
		if it.Type == "refund" && it.Email == "refundonly@test.com" {
			foundItem = true
		}
	}
	if !foundTrend || !foundItem {
		t.Errorf("trend/item missing: trend=%v item=%v body=%s", foundTrend, foundItem, rec.Body.String())
	}
}

func TestSliceM_StatsOrphanAndBlankRowsDoNotFabricate(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	now := time.Now().UTC()
	real := seedLifecycleTenant(t, app, "orphan-real@test.com", "active")
	sliceMSeedSub(t, app, real.Id, "pro", "active", `{}`, "paddle", now, now.AddDate(1, 0, 0))
	seedSliceMOrphanAndBlankRows(t, app, real, now)

	body := fetchSliceMStats(t, mux)
	assertSliceMStatsPanels(t, body, now)
	assertSliceMAttention(t, body)
}

// seedSliceMOrphanAndBlankRows seeds expired/orphan/blank-date rows
// that must not fabricate stats for the real tenant.
func seedSliceMOrphanAndBlankRows(t *testing.T, app core.App, real *core.Record, now time.Time) {
	t.Helper()
	// Expired sub whose key is linked only by activated_by (fallback path),
	// and one with no key at all.
	sliceMSeedSub(t, app, real.Id, "plus", "expired", `{}`, "", now.AddDate(-1, 0, 0), now.AddDate(0, -1, 0))
	seedErasureRecord(t, app, "license_keys", map[string]any{
		"key": "OZ-PLUS-SLICEM-ORPHAN-0001", "tier_key": "plus", "status": "activated",
		"expires_at": futureTestExpiryRFC3339(), "activated_by": real.Id,
	})
	noKey := seedLifecycleTenant(t, app, "orphan-nokey@test.com", "active")
	sliceMSeedSub(t, app, noKey.Id, "plus", "expired", `{}`, "", now.AddDate(-1, 0, 0), now.AddDate(0, -2, 0))

	// Orphan rows: tenant deleted out from under the subscription/key
	// rows (raw update bypasses relation validation, as a partially
	// erased production row would look).
	orphanActive := sliceMSeedSub(t, app, real.Id, "premium", "active", `{}`, "paddle", now, now.AddDate(0, 0, 10))
	orphanGrace := sliceMSeedSub(t, app, real.Id, "pro", "grace_period", `{}`, "paddle", now.AddDate(0, -1, 0), now.AddDate(0, 0, -1))
	orphanExpired := sliceMSeedSub(t, app, real.Id, "pro", "expired", `{}`, "", now.AddDate(-1, 0, 0), now.AddDate(0, 0, -5))
	orphanKey := seedErasureRecord(t, app, "license_keys", map[string]any{
		"key": "OZ-PRO-SLICEM-ORPHAN-0002", "tier_key": "pro", "status": "activated",
		"expires_at": futureTestExpiryRFC3339(), "activated_by": real.Id,
	})
	for _, sub := range []*core.Record{orphanActive, orphanGrace, orphanExpired} {
		sliceMRaw(t, app, "UPDATE subscriptions SET tenant_id = 'orphan000000001' WHERE id = {:id}",
			map[string]any{"id": sub.Id})
	}
	sliceMRaw(t, app, "UPDATE license_keys SET activated_by = 'orphan000000001' WHERE id = {:id}",
		map[string]any{"id": orphanKey.Id})

	// Blank-date funnel rows and a blank-kind adjustment.
	trial := seedErasureRecord(t, app, "trial_registrations", map[string]any{
		"hardware_fingerprint": "fp-slicem-blank", "first_seen_at": now.Format(time.RFC3339),
		"trial_expires_at": now.AddDate(0, 0, 14).Format(time.RFC3339),
		"platform":         "windows", "app_version": "0.0.44", "tenant_id": real.Id,
	})
	sliceMRaw(t, app, "UPDATE trial_registrations SET first_seen_at = '' WHERE id = {:id}",
		map[string]any{"id": trial.Id})
	paidBlank := sliceMSeedSub(t, app, real.Id, "pro", "revoked", `{}`, "paddle", now, now.AddDate(1, 0, 0))
	sliceMRaw(t, app, "UPDATE subscriptions SET starts_at = '' WHERE id = {:id}",
		map[string]any{"id": paidBlank.Id})
	adj := seedErasureRecord(t, app, "revenue_adjustments", map[string]any{
		"tenant_id": real.Id, "event_id": "adj-slicem-blank", "provider": "midtrans",
		"kind": "refund", "amount_idr": 49000, "currency": "IDR",
	})
	sliceMRaw(t, app, "UPDATE revenue_adjustments SET kind = '' WHERE id = {:id}",
		map[string]any{"id": adj.Id})
	seedErasureRecord(t, app, "revenue_events", map[string]any{
		"tenant_id": real.Id, "event_id": "evt-slicem-1", "provider": "paddle",
		"amount_usd": 9.99, "currency": "USD", "tier_key": "pro",
	})
}

// sliceMStatsBody is the admin stats response shape asserted below.
type sliceMStatsBody struct {
	TopSubscribers []struct {
		Email string `json:"email"`
	} `json:"topSubscribers"`
	ExpiringSoon []struct {
		Email string `json:"email"`
	} `json:"expiringSoon"`
	NeedsAttention []struct {
		Type   string `json:"type"`
		Email  string `json:"email"`
		Detail string `json:"detail"`
	} `json:"needsAttention"`
	RecentRevenueEvents []struct {
		Email string `json:"email"`
	} `json:"recentRevenueEvents"`
	TrialFunnel []struct {
		Month  string `json:"month"`
		Trials int    `json:"trials"`
	} `json:"trialFunnel"`
}

// fetchSliceMStats requests the admin stats panel.
func fetchSliceMStats(t *testing.T, mux http.Handler) sliceMStatsBody {
	t.Helper()
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/stats?refresh=1", sliceMAdmin, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("stats: got %d (%s)", rec.Code, rec.Body.String())
	}
	var body sliceMStatsBody
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatal(err)
	}
	return body
}

// assertSliceMStatsPanels pins top/expiring/revenue/funnel panels.
func assertSliceMStatsPanels(t *testing.T, body sliceMStatsBody, now time.Time) {
	t.Helper()
	for _, ts := range body.TopSubscribers {
		if ts.Email == "" {
			t.Errorf("orphan subscription fabricated a top subscriber: %+v", body.TopSubscribers)
		}
	}
	if len(body.ExpiringSoon) != 0 {
		t.Errorf("orphan expiring sub must be skipped, got %+v", body.ExpiringSoon)
	}
	if len(body.RecentRevenueEvents) != 1 || body.RecentRevenueEvents[0].Email != "orphan-real@test.com" {
		t.Errorf("revenue feed = %+v, want the real tenant's event with email", body.RecentRevenueEvents)
	}
	cur := now.Format("2006-01")
	for _, f := range body.TrialFunnel {
		if f.Month == cur && f.Trials != 0 {
			t.Errorf("blank first_seen_at counted as a trial in %s: %+v", cur, f)
		}
	}
}

// assertSliceMAttention pins the needs-attention panel.
func assertSliceMAttention(t *testing.T, body sliceMStatsBody) {
	t.Helper()
	var expiredActive, refundItem bool
	for _, it := range body.NeedsAttention {
		if it.Email == "" {
			t.Errorf("orphan row produced an attention item with no email: %+v", it)
		}
		if it.Type == "expired_active" && it.Email == "orphan-real@test.com" {
			expiredActive = true
		}
		if it.Type == "refund" && strings.HasPrefix(it.Detail, "adjustment —") {
			refundItem = true
		}
	}
	if !expiredActive {
		t.Error("expired sub with activated_by-only key must surface as expired_active")
	}
	if !refundItem {
		t.Error("blank-kind adjustment must surface as a generic adjustment item")
	}
}

func TestSliceM_StatsAttentionCapKeepsSeverityOrder(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	now := time.Now().UTC()
	// 21 integrity mismatches fill the 20-item panel; every lower
	// severity class must be pushed off, not interleaved.
	for i := 0; i < 21; i++ {
		tenant := seedLifecycleTenant(t, app, fmt.Sprintf("cap-integrity-%02d@test.com", i), "active")
		seedIntegrityReport(t, app, tenant.Id, fmt.Sprintf("cap-dev-%02d", i), buildVerdictMismatch, now)
	}
	quota := seedLifecycleTenant(t, app, "cap-quota@test.com", "active")
	seedSubscriptionWithLimits(t, app, quota.Id, "pro", "active", 1, 1, "[]")
	seedQuotaMachine(t, app, quota.Id, quotaDevA, false)
	seedQuotaMachine(t, app, quota.Id, quotaDevB, false)
	grace := seedLifecycleTenant(t, app, "cap-grace@test.com", "active")
	sliceMSeedSub(t, app, grace.Id, "pro", "grace_period", `{}`, "paddle", now.AddDate(0, -1, 0), now.AddDate(0, 0, -1))
	expired := seedLifecycleTenant(t, app, "cap-expired@test.com", "active")
	sliceMSeedSub(t, app, expired.Id, "pro", "expired", `{}`, "", now.AddDate(-1, 0, 0), now.AddDate(0, 0, -5))
	seedErasureRecord(t, app, "license_keys", map[string]any{
		"key": "OZ-PRO-SLICEM-CAP-0001", "tier_key": "pro", "status": "activated",
		"expires_at": futureTestExpiryRFC3339(), "activated_by": expired.Id,
	})
	seedErasureRecord(t, app, "revenue_adjustments", map[string]any{
		"tenant_id": grace.Id, "event_id": "adj-slicem-cap", "provider": "paddle",
		"kind": "refund", "amount_usd": 9.99, "currency": "USD",
	})

	items := fetchNeedsAttention(t, mux, "secret-admin-key")
	if len(items) != 20 {
		t.Fatalf("panel = %d items, want the 20 cap", len(items))
	}
	for _, it := range items {
		if it.Type != "integrity_mismatch" {
			t.Errorf("lower-severity item %q displaced an integrity finding under the cap", it.Type)
		}
	}
}

func TestSliceM_StatsIntegrityScanFailureStillAnswers(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	seedLifecycleTenant(t, app, "scanfail@test.com", "active")
	e, rec := sliceMEvent(&sliceMFaultApp{App: app, failQuery: buildIntegrityCollection},
		http.MethodGet, "/api/v1/admin/stats", sliceMAdmin, "")
	_ = handleAdminStats(e.App)(e)
	if rec.Code != http.StatusOK {
		t.Fatalf("stats with a failed integrity scan: got %d (%s), want 200 without integrity items",
			rec.Code, rec.Body.String())
	}
}

func TestSliceM_FxFetchNetworkAndDecodeFailuresFallBack(t *testing.T) {
	orig := fxRateURL
	defer func() { fxRateURL = orig }()
	// Unreachable upstream.
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
	url := srv.URL
	srv.Close()
	fxRateURL = url
	if rate, live := fetchFxRateLive(); live || rate != 0 {
		t.Errorf("unreachable FX upstream trusted: rate=%v live=%v", rate, live)
	}
	// 200 with a non-JSON body.
	bad := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_, _ = w.Write([]byte("not json"))
	}))
	defer bad.Close()
	fxRateURL = bad.URL
	if rate, live := fetchFxRateLive(); live || rate != 0 {
		t.Errorf("undecodable FX body trusted: rate=%v live=%v", rate, live)
	}
}

func TestSliceM_CountRecordsByFilterFailureIsZero(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	seedLifecycleTenant(t, app, "countme@test.com", "active")
	if got := countRecordsByFilter(app, "tenants", ""); got != 1 {
		t.Errorf("count all tenants = %d, want 1", got)
	}
	if got := countRecordsByFilter(app, "no_such_collection", ""); got != 0 {
		t.Errorf("count of a missing collection = %d, want 0", got)
	}
	if got := countRecordsByFilter(app, "tenants", "no_such_field = 'x'"); got != 0 {
		t.Errorf("count with a bad filter = %d, want 0", got)
	}
}

func TestSliceM_EnterpriseMrrEnvOverrideBounds(t *testing.T) {
	orig := TierPriceUSD["enterprise"]
	defer func() { TierPriceUSD["enterprise"] = orig }()
	for _, bad := range []string{"", "abc", "-5", "0", "12abc", "NaN", "+Inf"} {
		TierPriceUSD["enterprise"] = orig
		t.Setenv("OZ_ENTERPRISE_MRR_USD", bad)
		applyEnterpriseMrrOverride()
		if TierPriceUSD["enterprise"] != orig {
			t.Errorf("OZ_ENTERPRISE_MRR_USD=%q changed enterprise MRR to %v, want unchanged %v",
				bad, TierPriceUSD["enterprise"], orig)
		}
	}
	t.Setenv("OZ_ENTERPRISE_MRR_USD", " 123.5 ")
	applyEnterpriseMrrOverride()
	if TierPriceUSD["enterprise"] != 123.5 {
		t.Errorf("valid override not applied: %v, want 123.5", TierPriceUSD["enterprise"])
	}
}

// ── Dashboard: pagination bounds, refusals, stale session, limiter ─────

func TestSliceM_ListTenantsPaginationAndSearchBounds(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "bounds@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	cases := []struct {
		query           string
		wantPage        float64
		wantPerPage     float64
		wantSearchRunes int // -1 = do not check
	}{
		{"?page=0&perPage=0", 1, 25, -1},
		{"?page=-3&perPage=101", 1, 25, -1},
		{"?page=99999&perPage=100", 10000, 100, -1},
		{"?page=abc&perPage=xyz", 1, 25, -1},
		// Partially numeric input is garbage, not page 2.
		{"?page=2x&perPage=10x", 1, 25, -1},
		{"?search=" + strings.Repeat("a", 300), 1, 25, 254},
		// A multi-byte rune straddling the byte cap must not be split.
		{"?search=" + strings.Repeat("a", 253) + "é" + strings.Repeat("b", 20), 1, 25, 254},
	}
	for _, tc := range cases {
		rec := doJSON(mux, http.MethodGet, "/api/v1/admin/tenants"+tc.query, sliceMAdmin, "")
		if rec.Code != http.StatusOK {
			t.Fatalf("%s: got %d (%s)", tc.query, rec.Code, rec.Body.String())
		}
		var body struct {
			Page    float64 `json:"page"`
			PerPage float64 `json:"perPage"`
			Search  string  `json:"search"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
			t.Fatal(err)
		}
		if body.Page != tc.wantPage || body.PerPage != tc.wantPerPage {
			t.Errorf("%s: page/perPage = %v/%v, want %v/%v",
				tc.query, body.Page, body.PerPage, tc.wantPage, tc.wantPerPage)
		}
		if tc.wantSearchRunes >= 0 {
			if !utf8.ValidString(body.Search) || utf8.RuneCountInString(body.Search) != tc.wantSearchRunes {
				t.Errorf("%s: search truncated to %d runes (valid UTF-8 %v), want %d runes intact",
					tc.query, utf8.RuneCountInString(body.Search), utf8.ValidString(body.Search), tc.wantSearchRunes)
			}
		}
	}
}

func TestSliceM_DashboardActionRefusals(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "refusals@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	missing := "missing00000001"

	cases := []struct {
		name, method, path, auth, body string
		want                           int
	}{
		{"activate unauthenticated", http.MethodPost, "/api/v1/admin/tenants/" + tenantID + "/activate", "", "", http.StatusUnauthorized},
		{"activate missing tenant", http.MethodPost, "/api/v1/admin/tenants/" + missing + "/activate", sliceMAdmin, "", http.StatusNotFound},
		{"renew unauthenticated", http.MethodPost, "/api/v1/admin/tenants/" + tenantID + "/renew", "", `{"days":30}`, http.StatusUnauthorized},
		{"renew missing tenant", http.MethodPost, "/api/v1/admin/tenants/" + missing + "/renew", sliceMAdmin, `{"days":30}`, http.StatusNotFound},
		{"revoke missing tenant", http.MethodPost, "/api/v1/admin/tenants/" + missing + "/revoke", sliceMAdmin, "", http.StatusNotFound},
		{"tier-override unauthenticated", http.MethodPost, "/api/v1/admin/tenants/" + tenantID + "/tier-override", "", `{"tier_key":"plus"}`, http.StatusUnauthorized},
		{"tier-override missing tenant", http.MethodPost, "/api/v1/admin/tenants/" + missing + "/tier-override", sliceMAdmin, `{"tier_key":"plus"}`, http.StatusNotFound},
		{"tier-override malformed body", http.MethodPost, "/api/v1/admin/tenants/" + tenantID + "/tier-override", sliceMAdmin, `{oops`, http.StatusBadRequest},
		{"tier-override empty tier", http.MethodPost, "/api/v1/admin/tenants/" + tenantID + "/tier-override", sliceMAdmin, `{"reason":"x"}`, http.StatusBadRequest},
		{"tier-override oversized reason", http.MethodPost, "/api/v1/admin/tenants/" + tenantID + "/tier-override", sliceMAdmin,
			`{"tier_key":"plus","reason":"` + strings.Repeat("r", 1025) + `"}`, http.StatusBadRequest},
	}
	for _, tc := range cases {
		rec := doJSON(mux, tc.method, tc.path, tc.auth, tc.body)
		if rec.Code != tc.want {
			t.Errorf("%s: got %d, want %d (%s)", tc.name, rec.Code, tc.want, rec.Body.String())
		}
	}
	tenant, _ := app.FindRecordById("tenants", tenantID)
	if tenant.GetString("status") != "active" {
		t.Errorf("refusals changed tenant status to %q", tenant.GetString("status"))
	}
	if sub := findSubFor(t, app, tenantID); sub.GetString("tier_key") != "pro" {
		t.Errorf("refusals changed tier to %q", sub.GetString("tier_key"))
	}
}

func TestSliceM_RenewDefaultDaysExtendsByYear(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "renewdefault@test.com")
	seededExpiry := findSubFor(t, app, tenantID).GetDateTime("expires_at").Time()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenantID+"/renew", sliceMAdmin, `{}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("renew default: got %d (%s)", rec.Code, rec.Body.String())
	}
	var body map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &body)
	want := seededExpiry.Add(365 * 24 * time.Hour).UTC().Format(time.RFC3339)
	if body["expires_at"] != want {
		t.Errorf("expires_at = %v, want %s (seeded expiry + 365d)", body["expires_at"], want)
	}
}

func TestSliceM_AdminAuthStaleSessionAndFailureLimiter(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "limiter@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	webOtpStore.createSession(hashWebToken("stale-session-token"), "missing00000001")
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/tenants", "Bearer stale-session-token", "")
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("stale admin session: got %d, want 401 (%s)", rec.Code, rec.Body.String())
	}

	for i := 0; i < adminAuthFailureMax; i++ {
		doJSON(mux, http.MethodGet, "/api/v1/admin/tenants", "Bearer wrong-key", "")
	}
	rec = doJSON(mux, http.MethodGet, "/api/v1/admin/tenants", sliceMAdmin, "")
	if rec.Code != http.StatusTooManyRequests {
		t.Errorf("correct key after %d failures: got %d, want 429 (%s)",
			adminAuthFailureMax, rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodGet, "/api/v1/admin/license-addons?key=OZ-X", sliceMAdmin, "")
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("addon gate after limiter exhaustion: got %d, want 401 (%s)", rec.Code, rec.Body.String())
	}
}

func TestSliceM_DashboardFaultsAre500NotFalseSuccess(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "dashfault@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	run := func(name string, fault *sliceMFaultApp, handler func(core.App) func(*core.RequestEvent) error,
		method, path, body string, pathID string) {
		t.Helper()
		e, rec := sliceMEvent(fault, method, path, sliceMAdmin, body)
		if pathID != "" {
			e.Request.SetPathValue("id", pathID)
		}
		_ = handler(e.App)(e)
		if rec.Code != http.StatusInternalServerError {
			t.Errorf("%s: got %d, want 500 (%s)", name, rec.Code, rec.Body.String())
		}
	}
	base := "/api/v1/admin/tenants/" + tenantID
	run("list count query", &sliceMFaultApp{App: app, failQuery: "tenants"},
		handleAdminListTenants, http.MethodGet, "/api/v1/admin/tenants", "", "")
	run("list page query", &sliceMFaultApp{App: app, failQuery: "tenants", failQueryAt: 2},
		handleAdminListTenants, http.MethodGet, "/api/v1/admin/tenants", "", "")
	run("activate save", &sliceMFaultApp{App: app, failSave: "tenants"},
		handleAdminActivate, http.MethodPost, base+"/activate", "", tenantID)
	run("renew save", &sliceMFaultApp{App: app, failSave: "subscriptions"},
		handleAdminRenew, http.MethodPost, base+"/renew", `{"days":30}`, tenantID)
	run("revoke save", &sliceMFaultApp{App: app, failSave: "tenants"},
		handleAdminRevoke, http.MethodPost, base+"/revoke", "", tenantID)
	run("tier-override lookup", &sliceMFaultApp{App: app, failQuery: "subscriptions"},
		handleAdminTierOverride, http.MethodPost, base+"/tier-override", `{"tier_key":"plus"}`, tenantID)
	run("tier-override save", &sliceMFaultApp{App: app, failSave: "subscriptions"},
		handleAdminTierOverride, http.MethodPost, base+"/tier-override", `{"tier_key":"plus"}`, tenantID)

	e, rec := sliceMEvent(&sliceMFaultApp{App: app, failQuery: "tenants"},
		http.MethodGet, "/api/v1/admin/health", sliceMAdmin, "")
	_ = handleAdminHealth(e.App)(e)
	var health map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &health)
	if rec.Code != http.StatusOK || health["db_ok"] != false {
		t.Errorf("health with failed DB ping: code=%d db_ok=%v, want 200/false", rec.Code, health["db_ok"])
	}
	tenant, _ := app.FindRecordById("tenants", tenantID)
	if tenant.GetString("status") != "active" {
		t.Errorf("failed activate/revoke saves changed status to %q", tenant.GetString("status"))
	}
	if sub := findSubFor(t, app, tenantID); sub.GetString("tier_key") != "pro" {
		t.Errorf("failed tier-override save changed tier to %q", sub.GetString("tier_key"))
	}
}

// ── Addons + enterprise codes ───────────────────────────────────────────

func TestSliceM_AddonBoundsAndRefusals(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	seedLicenseKeyWithAddons(t, app, "OZ-SLICEM-ADDON-01", "plus", `["priority_support"]`)
	longKey := strings.Repeat("K", 101)

	cases := []struct {
		name, method, body string
		want               int
	}{
		{"add oversized license_key", http.MethodPost,
			`{"license_key":"` + longKey + `","addon_id":"x"}`, http.StatusBadRequest},
		{"remove malformed body", http.MethodDelete, `{oops`, http.StatusBadRequest},
		{"remove oversized license_key", http.MethodDelete,
			`{"license_key":"` + longKey + `","addon_id":"x"}`, http.StatusBadRequest},
		{"remove missing key", http.MethodDelete,
			`{"license_key":"OZ-NOSUCH-SLICEM","addon_id":"x"}`, http.StatusNotFound},
	}
	for _, tc := range cases {
		rec := doJSON(mux, tc.method, "/api/v1/admin/license-addons", sliceMAdmin, tc.body)
		if rec.Code != tc.want {
			t.Errorf("%s: got %d, want %d (%s)", tc.name, rec.Code, tc.want, rec.Body.String())
		}
	}
}

func TestSliceM_AddonFaultsAre500AndWriteNothing(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	seedLicenseKeyWithAddons(t, app, "OZ-SLICEM-FAULT-01", "plus", `["priority_support"]`)

	run := func(name string, fault *sliceMFaultApp, handler func(core.App) func(*core.RequestEvent) error, method, body string) {
		t.Helper()
		e, rec := sliceMEvent(fault, method, "/api/v1/admin/license-addons", sliceMAdmin, body)
		_ = handler(e.App)(e)
		if rec.Code != http.StatusInternalServerError {
			t.Errorf("%s: got %d, want 500 (%s)", name, rec.Code, rec.Body.String())
		}
	}
	add := `{"license_key":"OZ-SLICEM-FAULT-01","addon_id":"advanced_analytics"}`
	remove := `{"license_key":"OZ-SLICEM-FAULT-01","addon_id":"priority_support"}`
	run("add lookup", &sliceMFaultApp{App: app, failQuery: "license_keys"}, handleAddLicenseAddon, http.MethodPost, add)
	run("add save", &sliceMFaultApp{App: app, failSave: "license_keys"}, handleAddLicenseAddon, http.MethodPost, add)
	run("remove lookup", &sliceMFaultApp{App: app, failQuery: "license_keys"}, handleRemoveLicenseAddon, http.MethodDelete, remove)
	run("remove save", &sliceMFaultApp{App: app, failSave: "license_keys"}, handleRemoveLicenseAddon, http.MethodDelete, remove)

	key, err := app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEM-FAULT-01")
	if err != nil {
		t.Fatal(err)
	}
	if got := parseAddonsFromRecord(key); len(got) != 1 || got[0] != "priority_support" {
		t.Errorf("addons after failed writes = %v, want [priority_support] unchanged", got)
	}
}

func TestSliceM_AdminSessionGateForAddonsAndEnterprise(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	seedLicenseKeyWithAddons(t, app, "OZ-SLICEM-SESS-01", "plus", `[]`)

	_, adminToken := seedDashboardTenant(t, app, "session-admin@test.com")
	t.Setenv("OZ_ADMIN_EMAIL", "session-admin@test.com")
	rec := doJSON(mux, http.MethodGet, "/api/v1/admin/license-addons?key=OZ-SLICEM-SESS-01",
		"Bearer "+adminToken, "")
	if rec.Code != http.StatusOK {
		t.Fatalf("admin session list addons: got %d (%s)", rec.Code, rec.Body.String())
	}
	rec = doJSON(mux, http.MethodPost, "/api/v1/admin/enterprise-codes", "Bearer "+adminToken,
		`{"custom_code":"SLICEM-SESS-01","email":"lead@example.com"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("admin session generate code: got %d (%s)", rec.Code, rec.Body.String())
	}
	row, err := app.FindFirstRecordByData("enterprise_approvals", "code", "SLICEM-SESS-01")
	if err != nil || row.GetString("created_by") != "session-admin@test.com" {
		t.Errorf("created_by = %v (err %v), want the admin session email", row, err)
	}

	_, userToken := seedDashboardTenant(t, app, "session-user@test.com")
	rec = doJSON(mux, http.MethodGet, "/api/v1/admin/license-addons?key=OZ-SLICEM-SESS-01",
		"Bearer "+userToken, "")
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("non-admin session: got %d, want 401", rec.Code)
	}
	admin, _ := app.FindFirstRecordByData("tenants", "email", "session-admin@test.com")
	admin.Set("status", "suspended")
	if err := app.Save(admin); err != nil {
		t.Fatal(err)
	}
	rec = doJSON(mux, http.MethodGet, "/api/v1/admin/license-addons?key=OZ-SLICEM-SESS-01",
		"Bearer "+adminToken, "")
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("suspended admin session: got %d, want 401", rec.Code)
	}

	_, defaultToken := seedDashboardTenant(t, app, defaultAdminEmail)
	t.Setenv("OZ_ADMIN_EMAIL", "")
	rec = doJSON(mux, http.MethodGet, "/api/v1/admin/license-addons?key=OZ-SLICEM-SESS-01",
		"Bearer "+defaultToken, "")
	if rec.Code != http.StatusOK {
		t.Errorf("default admin session: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
	webOtpStore.createSession(hashWebToken("addon-stale-token"), "missing00000001")
	rec = doJSON(mux, http.MethodGet, "/api/v1/admin/license-addons?key=OZ-SLICEM-SESS-01",
		"Bearer addon-stale-token", "")
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("stale session: got %d, want 401", rec.Code)
	}
}

func TestSliceM_EnterpriseListAndGenerateRefusals(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	for _, body := range []string{
		`{"custom_code":"SLICEM-BAD-01","email":"not-an-email"}`,
		"{\"custom_code\":\"SLICEM-BAD-02\",\"prospect_name\":\"Acme\\u0007Corp\"}",
	} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/enterprise-codes", sliceMAdmin, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("generate %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
	}
	for _, code := range []string{"SLICEM-LIST-01", "SLICEM-LIST-02"} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/enterprise-codes", sliceMAdmin,
			`{"custom_code":"`+code+`","email":"lead@example.com","prospect_name":"Lead Co"}`)
		if rec.Code != http.StatusOK {
			t.Fatalf("generate %s: got %d (%s)", code, rec.Code, rec.Body.String())
		}
	}
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/enterprise-codes", sliceMAdmin,
		`{"custom_code":"SLICEM-LIST-01"}`)
	if rec.Code != http.StatusConflict {
		t.Errorf("duplicate code: got %d, want 409 (%s)", rec.Code, rec.Body.String())
	}

	list := func(query string) (int, []map[string]any) {
		rec := doJSON(mux, http.MethodGet, "/api/v1/admin/enterprise-codes"+query, sliceMAdmin, "")
		var body struct {
			Codes []map[string]any `json:"codes"`
			Total int              `json:"total"`
		}
		_ = json.Unmarshal(rec.Body.Bytes(), &body)
		if body.Total != len(body.Codes) {
			t.Errorf("list %s: total %d != %d codes", query, body.Total, len(body.Codes))
		}
		return rec.Code, body.Codes
	}
	if code, codes := list(""); code != http.StatusOK || len(codes) != 2 {
		t.Errorf("list all: code=%d codes=%v, want 200 with 2", code, codes)
	}
	if code, codes := list("?status=unused"); code != http.StatusOK || len(codes) != 2 {
		t.Errorf("list unused: code=%d codes=%v, want 200 with 2", code, codes)
	}
	if code, codes := list("?status=redeemed"); code != http.StatusOK || len(codes) != 0 {
		t.Errorf("list redeemed: code=%d codes=%v, want 200 with 0", code, codes)
	}
	if code, codes := list("?status=%27%20OR%201=1--"); code != http.StatusOK || len(codes) != 0 {
		t.Errorf("list injection-shaped status: code=%d codes=%v, want 200 with 0", code, codes)
	}
}

func TestSliceM_EnterpriseFaultsAre500AndMintNothing(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	e, rec := sliceMEvent(&sliceMFaultApp{App: app, failCollection: "enterprise_approvals"},
		http.MethodPost, "/api/v1/admin/enterprise-codes", sliceMAdmin,
		`{"custom_code":"SLICEM-COLL-01"}`)
	_ = handleGenerateEnterpriseCode(e.App)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("missing collection: got %d, want 500 (%s)", rec.Code, rec.Body.String())
	}
	e, rec = sliceMEvent(&sliceMFaultApp{App: app, failSave: "enterprise_approvals"},
		http.MethodPost, "/api/v1/admin/enterprise-codes", sliceMAdmin,
		`{"custom_code":"SLICEM-SAVE-01"}`)
	_ = handleGenerateEnterpriseCode(e.App)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("save failure: got %d, want 500 (%s)", rec.Code, rec.Body.String())
	}
	e, rec = sliceMEvent(&sliceMFaultApp{App: app, failQuery: "enterprise_approvals"},
		http.MethodGet, "/api/v1/admin/enterprise-codes", sliceMAdmin, "")
	_ = handleListEnterpriseCodes(e.App)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("list query failure: got %d, want 500 (%s)", rec.Code, rec.Body.String())
	}
	rows, _ := app.FindRecordsByFilter("enterprise_approvals", "id != ''", "", 0, 0)
	if len(rows) != 0 {
		t.Errorf("failed generates minted %d codes, want 0", len(rows))
	}
}

func TestSliceM_AdminIdentityAndActorLabels(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	tenantID, token := seedDashboardTenant(t, app, "labels@test.com")
	webOtpStore.createSession(hashWebToken("labels-stale"), "missing00000001")

	cases := []struct {
		name, auth, wantIdentity, wantActor string
	}{
		{"admin key", sliceMAdmin, "admin_key", "admin-key"},
		{"no header", "", "unknown", "admin-session"},
		{"unknown token", "Bearer nope", "unknown", "admin-session"},
		{"stale session", "Bearer labels-stale", "unknown", "admin-session:missing00000001"},
		{"live session", "Bearer " + token, "labels@test.com", "admin-session:" + tenantID},
	}
	for _, tc := range cases {
		e, _ := sliceMEvent(app, http.MethodPost, "/api/v1/admin/enterprise-codes", tc.auth, "")
		if got := adminIdentity(app, e); got != tc.wantIdentity {
			t.Errorf("%s: adminIdentity = %q, want %q", tc.name, got, tc.wantIdentity)
		}
		if got := adminActor(e); got != tc.wantActor {
			t.Errorf("%s: adminActor = %q, want %q", tc.name, got, tc.wantActor)
		}
	}
	if got := maskAdminWho("labels@test.com"); strings.Contains(got, "labels") || !strings.Contains(got, "@test.com") {
		t.Errorf("maskAdminWho(email) = %q, want masked local part", got)
	}
	if got := maskAdminWho("admin_key"); got != "admin_key" {
		t.Errorf("maskAdminWho(admin_key) = %q, want unchanged label", got)
	}
}

// ── Tenant lifecycle: refusals and bounds ───────────────────────────────

func TestSliceM_LifecycleRefusals(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "liferefuse@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	missing := "missing00000001"
	base := "/api/v1/admin/tenants/"

	cases := []struct {
		name, method, path, auth, body string
		want                           int
	}{
		{"patch missing tenant", http.MethodPatch, base + missing, sliceMAdmin, `{"phone":"+62812345678"}`, http.StatusNotFound},
		{"patch malformed body", http.MethodPatch, base + tenantID, sliceMAdmin, `{oops`, http.StatusBadRequest},
		{"patch phone with letters", http.MethodPatch, base + tenantID, sliceMAdmin, `{"phone":"call-me"}`, http.StatusBadRequest},
		{"region malformed body", http.MethodPost, base + tenantID + "/region", sliceMAdmin, `{oops`, http.StatusBadRequest},
		{"revoke device unauthenticated", http.MethodPost, base + tenantID + "/devices/some-device/revoke", "", "", http.StatusUnauthorized},
		{"grant unauthenticated", http.MethodPost, base + tenantID + "/grant-subscription", "",
			`{"tier_key":"pro","months":6,"reason":"transfer"}`, http.StatusUnauthorized},
		{"grant missing tenant", http.MethodPost, base + missing + "/grant-subscription", sliceMAdmin,
			`{"tier_key":"pro","months":6,"reason":"transfer"}`, http.StatusNotFound},
		{"grant malformed body", http.MethodPost, base + tenantID + "/grant-subscription", sliceMAdmin, `{oops`, http.StatusBadRequest},
		{"grant oversized reason", http.MethodPost, base + tenantID + "/grant-subscription", sliceMAdmin,
			`{"tier_key":"pro","months":6,"reason":"` + strings.Repeat("r", 1025) + `"}`, http.StatusBadRequest},
		{"grant negative months", http.MethodPost, base + tenantID + "/grant-subscription", sliceMAdmin,
			`{"tier_key":"pro","months":-2,"reason":"transfer"}`, http.StatusBadRequest},
		{"grant malformed expires_at", http.MethodPost, base + tenantID + "/grant-subscription", sliceMAdmin,
			`{"tier_key":"pro","expires_at":"next year","reason":"transfer"}`, http.StatusBadRequest},
		{"grant expires_at beyond 10 years", http.MethodPost, base + tenantID + "/grant-subscription", sliceMAdmin,
			"{\"tier_key\":\"pro\",\"expires_at\":\"" + beyondCapTestDate() + "\",\"reason\":\"transfer\"}", http.StatusBadRequest},
		{"delete missing tenant", http.MethodDelete, base + missing, sliceMAdmin,
			`{"confirm_email":"liferefuse@test.com"}`, http.StatusNotFound},
	}
	for _, tc := range cases {
		rec := doJSON(mux, tc.method, tc.path, tc.auth, tc.body)
		if rec.Code != tc.want {
			t.Errorf("%s: got %d, want %d (%s)", tc.name, rec.Code, tc.want, rec.Body.String())
		}
	}

	nilBody := func(name string, handler func(core.App) func(*core.RequestEvent) error, method, path string) {
		e, rec := sliceMEvent(app, method, path, sliceMAdmin, "")
		e.Request.Body = nil
		e.Request.SetPathValue("id", tenantID)
		_ = handler(e.App)(e)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s nil body: got %d, want 400 (%s)", name, rec.Code, rec.Body.String())
		}
	}
	nilBody("patch", handleAdminUpdateTenant, http.MethodPatch, base+tenantID)
	nilBody("region", handleAdminSetRegion, http.MethodPost, base+tenantID+"/region")
	nilBody("grant", handleAdminGrantSubscription, http.MethodPost, base+tenantID+"/grant-subscription")

	e, rec := sliceMEvent(app, http.MethodPost, base+tenantID+"/devices//revoke", sliceMAdmin, "")
	e.Request.SetPathValue("id", tenantID)
	e.Request.SetPathValue("deviceId", "")
	_ = handleAdminRevokeDevice(e.App)(e)
	if rec.Code != http.StatusBadRequest {
		t.Errorf("empty device id: got %d, want 400 (%s)", rec.Code, rec.Body.String())
	}
}

func TestSliceM_LifecycleSaveFaultsAre500(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "lifefault@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	machines, _ := app.FindRecordsByFilter("tenant_machines", "tenant_id = {:tid}", "", 0, 0,
		map[string]any{"tid": tenantID})
	if len(machines) != 1 {
		t.Fatalf("seeded machines = %d, want 1", len(machines))
	}

	run := func(name string, fault *sliceMFaultApp, handler func(core.App) func(*core.RequestEvent) error,
		method, path, body string, pathValues map[string]string, want int) {
		t.Helper()
		e, rec := sliceMEvent(fault, method, path, sliceMAdmin, body)
		for k, v := range pathValues {
			e.Request.SetPathValue(k, v)
		}
		_ = handler(e.App)(e)
		if rec.Code != want {
			t.Errorf("%s: got %d, want %d (%s)", name, rec.Code, want, rec.Body.String())
		}
	}
	base := "/api/v1/admin/tenants/" + tenantID
	run("patch save", &sliceMFaultApp{App: app, failSave: "tenants"}, handleAdminUpdateTenant,
		http.MethodPatch, base, `{"phone":"+62812345678"}`, map[string]string{"id": tenantID}, http.StatusInternalServerError)
	run("region save", &sliceMFaultApp{App: app, failSave: "tenants"}, handleAdminSetRegion,
		http.MethodPost, base+"/region", `{"region":"global","reason":"residency"}`, map[string]string{"id": tenantID}, http.StatusInternalServerError)
	run("revoke device save", &sliceMFaultApp{App: app, failSave: "tenant_machines"}, handleAdminRevokeDevice,
		http.MethodPost, base+"/devices/"+machines[0].Id+"/revoke", "",
		map[string]string{"id": tenantID, "deviceId": machines[0].Id}, http.StatusInternalServerError)

	bare := seedLifecycleTenant(t, app, "grantfault@test.com", "revoked")
	seedQuotaMachine(t, app, bare.Id, "grant-fault-dev", true)
	grantBody := `{"tier_key":"pro","months":6,"reason":"transfer"}`
	grantPath := "/api/v1/admin/tenants/" + bare.Id + "/grant-subscription"
	run("grant subscriptions collection", &sliceMFaultApp{App: app, failCollection: "subscriptions"},
		handleAdminGrantSubscription, http.MethodPost, grantPath, grantBody,
		map[string]string{"id": bare.Id}, http.StatusInternalServerError)
	run("grant subscription save", &sliceMFaultApp{App: app, failSave: "subscriptions"},
		handleAdminGrantSubscription, http.MethodPost, grantPath, grantBody,
		map[string]string{"id": bare.Id}, http.StatusInternalServerError)
	if sub := findSubFor(t, app, bare.Id); sub != nil {
		t.Errorf("failed grants created a subscription: %s", sub.Id)
	}
	run("grant tenant flip save", &sliceMFaultApp{App: app, failSave: "tenants"},
		handleAdminGrantSubscription, http.MethodPost, grantPath, grantBody,
		map[string]string{"id": bare.Id}, http.StatusOK)
	after, _ := app.FindRecordById("tenants", bare.Id)
	if after.GetString("status") != "revoked" {
		t.Errorf("tenant status = %q after failed flip, want revoked (unchanged)", after.GetString("status"))
	}
	if sub := findSubFor(t, app, bare.Id); sub == nil {
		t.Error("grant subscription missing after best-effort flip failure")
	}
}

func TestSliceM_GrantDeviceClearFailureIsBestEffort(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	bare := seedLifecycleTenant(t, app, "grantclear@test.com", "revoked")
	seedQuotaMachine(t, app, bare.Id, "grant-clear-dev", true)

	e, rec := sliceMEvent(&sliceMFaultApp{App: app, failSave: "tenant_machines"},
		http.MethodPost, "/api/v1/admin/tenants/"+bare.Id+"/grant-subscription", sliceMAdmin,
		`{"tier_key":"pro","months":6,"reason":"transfer"}`)
	e.Request.SetPathValue("id", bare.Id)
	_ = handleAdminGrantSubscription(e.App)(e)
	if rec.Code != http.StatusOK {
		t.Fatalf("grant with failing device clear: got %d (%s), want 200 best-effort", rec.Code, rec.Body.String())
	}
	after, _ := app.FindRecordById("tenants", bare.Id)
	if after.GetString("status") != "active" {
		t.Errorf("tenant status = %q, want active", after.GetString("status"))
	}
	machines, _ := app.FindRecordsByFilter("tenant_machines", "tenant_id = {:tid}", "", 0, 0,
		map[string]any{"tid": bare.Id})
	if len(machines) != 1 || formatDateField(machines[0], "revoked_at") == "" {
		t.Errorf("device revocation should remain after the failed clear: %v", machines)
	}
}

func TestSliceM_ClearTenantDeviceRevocationsFaults(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "clearfault@test.com", "active")
	seedQuotaMachine(t, app, tenant.Id, "clear-dev-1", true)
	seedQuotaMachine(t, app, tenant.Id, "clear-dev-2", true)
	seedQuotaMachine(t, app, tenant.Id, "clear-dev-3", false)

	if _, err := clearTenantDeviceRevocations(
		&sliceMFaultApp{App: app, failQuery: "tenant_machines"}, tenant.Id); err == nil {
		t.Error("query failure must surface, not read as no devices")
	}
	cleared, err := clearTenantDeviceRevocations(
		&sliceMFaultApp{App: app, failSave: "tenant_machines"}, tenant.Id)
	if err == nil || cleared != 0 {
		t.Errorf("save failures: cleared=%d err=%v, want 0 with the first error kept", cleared, err)
	}
	cleared, err = clearTenantDeviceRevocations(app, tenant.Id)
	if err != nil || cleared != 2 {
		t.Errorf("control clear: cleared=%d err=%v, want 2/nil", cleared, err)
	}
}

// ── Erasure cascade: every fault rolls the whole delete back ───────────

func TestSliceM_DeleteTenantFaultMatrixRollsBack(t *testing.T) {
	cases := []struct {
		name  string
		fault func(app core.App) *sliceMFaultApp
		seed  func(t *testing.T, app core.App, tenantID string)
	}{
		{"identity collection lookup", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failCollection: identityCollection}
		}, nil},
		{"identity read", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: identityCollection}
		}, nil},
		{"identity events delete", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: identityEventCollection}
		}, nil},
		{"identity by-email delete", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: identityCollection, failQueryAt: 2}
		}, nil},
		{"subscriptions read", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: "subscriptions"}
		}, nil},
		{"trial email log delete", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: "trial_email_log"}
		}, func(t *testing.T, app core.App, tenantID string) {
			// The test app does not provision trial_email_log; without
			// it the cascade legitimately skips the (absent) collection.
			if err := ensureTrialEmailLogCollection(app); err != nil {
				t.Fatal(err)
			}
			sliceMSeedSub(t, app, tenantID, "pro", "expired", `{}`, "",
				time.Now().UTC().AddDate(-1, 0, 0), time.Now().UTC().AddDate(0, -1, 0))
		}},
		{"subscription delete", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failDelete: "subscriptions"}
		}, func(t *testing.T, app core.App, tenantID string) {
			sliceMSeedSub(t, app, tenantID, "pro", "expired", `{}`, "",
				time.Now().UTC().AddDate(-1, 0, 0), time.Now().UTC().AddDate(0, -1, 0))
		}},
		{"trial registrations read", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: "trial_registrations"}
		}, nil},
		{"trial claims read", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: "trial_claims"}
		}, nil},
		{"trial fraud retention save", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failSave: trialFraudCollection}
		}, func(t *testing.T, app core.App, tenantID string) {
			now := time.Now().UTC()
			seedErasureRecord(t, app, "trial_registrations", map[string]any{
				"hardware_fingerprint": "fp-slicem-erasure", "first_seen_at": now.Format(time.RFC3339),
				"trial_expires_at": now.AddDate(0, 0, 14).Format(time.RFC3339),
				"platform":         "windows", "app_version": "0.0.44", "tenant_id": tenantID,
			})
		}},
		{"machines collection lookup", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failCollection: "tenant_machines"}
		}, nil},
		{"machine delete", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failDelete: "tenant_machines"}
		}, func(t *testing.T, app core.App, tenantID string) {
			seedQuotaMachine(t, app, tenantID, "erasure-dev", false)
		}},
		{"license keys read", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: "license_keys"}
		}, nil},
		{"license key unlink save", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failSave: "license_keys"}
		}, func(t *testing.T, app core.App, tenantID string) {
			seedErasureRecord(t, app, "license_keys", map[string]any{
				"key": "OZ-PRO-SLICEM-ERASE-01", "tier_key": "pro", "status": "activated",
				"expires_at": futureTestExpiryRFC3339(), "activated_by": tenantID,
			})
		}},
		{"revenue events collection lookup", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failCollection: "revenue_events"}
		}, nil},
		{"revenue events read", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: "revenue_events"}
		}, nil},
		{"revenue adjustments collection lookup", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failCollection: "revenue_adjustments"}
		}, nil},
		{"revenue adjustments read", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failQuery: "revenue_adjustments"}
		}, nil},
		{"revenue adjustment anonymize save", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failSave: "revenue_adjustments"}
		}, func(t *testing.T, app core.App, tenantID string) {
			seedErasureRecord(t, app, "revenue_adjustments", map[string]any{
				"tenant_id": tenantID, "event_id": "adj-slicem-erasure", "provider": "paddle",
				"kind": "refund", "amount_usd": 9.99, "currency": "USD",
			})
		}},
		{"trial registrations collection lookup", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failCollection: "trial_registrations"}
		}, nil},
		{"trial claims collection lookup", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failCollection: "trial_claims"}
		}, nil},
		{"revenue anonymize update", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app}
		}, func(t *testing.T, app core.App, tenantID string) {
			seedErasureRecord(t, app, "revenue_events", map[string]any{
				"tenant_id": tenantID, "event_id": "evt-slicem-erasure", "provider": "paddle",
				"amount_usd": 9.99, "currency": "USD", "tier_key": "pro",
			})
			sliceMRaw(t, app, "CREATE TRIGGER slicem_no_anon BEFORE UPDATE ON revenue_events "+
				"BEGIN SELECT RAISE(ABORT, 'injected anonymize failure'); END", nil)
		}},
		{"login lockout row delete", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app}
		}, func(t *testing.T, app core.App, tenantID string) {
			seedErasureLockoutRow(t, app, "erasure-fault@test.com")
			sliceMRaw(t, app, "CREATE TRIGGER slicem_no_lockout_delete BEFORE DELETE ON rate_limit_login_lockouts "+
				"BEGIN SELECT RAISE(ABORT, 'injected lockout failure'); END", nil)
		}},
		{"tenant delete", func(app core.App) *sliceMFaultApp {
			return &sliceMFaultApp{App: app, failDelete: "tenants"}
		}, nil},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			app, _ := dashboardMux(t)
			defer app.Cleanup()
			tenant := seedLifecycleTenant(t, app, "erasure-fault@test.com", "active")
			if tc.seed != nil {
				tc.seed(t, app, tenant.Id)
			}
			t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
			t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
			e, rec := sliceMEvent(tc.fault(app), http.MethodDelete,
				"/api/v1/admin/tenants/"+tenant.Id, sliceMAdmin,
				`{"confirm_email":"erasure-fault@test.com","reason":"cleanup"}`)
			e.Request.SetPathValue("id", tenant.Id)
			_ = handleAdminDeleteTenant(e.App)(e)
			if rec.Code != http.StatusInternalServerError {
				t.Fatalf("got %d, want 500 (%s)", rec.Code, rec.Body.String())
			}
			if _, err := app.FindRecordById("tenants", tenant.Id); err != nil {
				t.Errorf("tenant must survive the rolled-back cascade: %v", err)
			}
		})
	}
}

func TestSliceM_BrokenSigningKeyIs500NotUnsignedSuccess(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "signfail@test.com")
	seededExpiry := formatDateField(findSubFor(t, app, tenantID), "expires_at")
	bare := seedLifecycleTenant(t, app, "signfail-grant@test.com", "revoked")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	// A corrupt/too-small RSA key makes signSubscription error. Every
	// re-signing admin path must refuse rather than persist a row whose
	// signed payload the POS cannot trust.
	orig := privateKey
	defer func() { privateKey = orig }()
	privateKey = &rsa.PrivateKey{
		PublicKey: rsa.PublicKey{N: big.NewInt(3233), E: 65537},
		D:         big.NewInt(3),
	}
	cases := []struct{ name, path, body string }{
		{"renew", "/api/v1/admin/tenants/" + tenantID + "/renew", `{"days":30}`},
		{"tier-override", "/api/v1/admin/tenants/" + tenantID + "/tier-override", `{"tier_key":"plus","reason":"x"}`},
		{"grant", "/api/v1/admin/tenants/" + bare.Id + "/grant-subscription", `{"tier_key":"pro","months":6,"reason":"transfer"}`},
	}
	for _, tc := range cases {
		rec := doJSON(mux, http.MethodPost, tc.path, sliceMAdmin, tc.body)
		if rec.Code != http.StatusInternalServerError {
			t.Errorf("%s with a broken signing key: got %d, want 500 (%s)", tc.name, rec.Code, rec.Body.String())
		}
	}
	if sub := findSubFor(t, app, bare.Id); sub != nil {
		t.Errorf("grant persisted a subscription despite the signing failure: %s", sub.Id)
	}
	if sub := findSubFor(t, app, tenantID); sub.GetString("tier_key") != "pro" ||
		formatDateField(sub, "expires_at") != seededExpiry {
		t.Errorf("renew/tier-override mutated the subscription despite the signing failure: tier=%q expires=%q",
			sub.GetString("tier_key"), formatDateField(sub, "expires_at"))
	}
}
