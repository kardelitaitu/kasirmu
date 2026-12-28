package main

// Slice B1 tests for web_dashboard.go's session resolver and usage
// handler: the origin gate in front of resolveWebSession, the
// ghost-tenant session drop, both usage query-fault 500s, the
// maxKDSForTier entitlement table, and the zeroed no-subscription
// usage answer. Each test asserts the observable contract — exact
// status, exact body, session-store side effects, and that no
// tenant/token/fault detail leaks — not merely that a branch ran.
//
// Session tokens here are unique per test: webOtpStore is a global
// shared across the whole package test binary, so a reused token
// could collide with another lane's session.

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"reflect"
	"strings"
	"testing"
)

// webDashB1Session registers a session for tenantID under a
// caller-chosen unique token and removes it when the test ends, so
// the global store is left as it was found.
func webDashB1Session(t *testing.T, tenantID, token string) string {
	t.Helper()
	webOtpStore.createSession(hashWebToken(token), tenantID)
	t.Cleanup(func() { webOtpStore.deleteSession(hashWebToken(token)) })
	return token
}

// webDashB1ExactBody decodes rec as JSON and requires it to equal
// want exactly — no extra fields, no missing fields.
func webDashB1ExactBody(t *testing.T, rec *httptest.ResponseRecorder, want map[string]any) {
	t.Helper()
	var got map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &got); err != nil {
		t.Fatalf("response is not JSON (%v): %s", err, rec.Body.String())
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("body = %v, want exactly %v", got, want)
	}
}

// webDashB1NoLeak requires none of the given strings to appear in
// the response body.
func webDashB1NoLeak(t *testing.T, rec *httptest.ResponseRecorder, secrets ...string) {
	t.Helper()
	for _, s := range secrets {
		if s != "" && strings.Contains(rec.Body.String(), s) {
			t.Errorf("response body leaks %q: %s", s, rec.Body.String())
		}
	}
}

// The origin gate runs before any token handling: a foreign browser
// origin is refused 403 even with a valid session (and even with no
// token at all, so the refusal reveals nothing about auth state),
// the session is neither consumed nor dropped, and the same token
// then succeeds from an allowed origin and from a non-browser
// caller with no Origin header.
func TestWebDashboardSessionUsage_OriginForeignAllowedMissing(t *testing.T) {
	t.Setenv("OZ_WEB_ALLOWED_ORIGINS", "https://kasir.mu")
	t.Setenv("OZ_CORS_ORIGINS", "")
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	tenantID, token := seedDashboardTenant(t, app, "b1-origin@test.com")
	auth := "Bearer " + token

	// Foreign origin + valid session: 403, exact body, no usage data.
	rec := webRequest(t, se, http.MethodGet, "/api/v1/web/usage", "",
		"https://evil-b1.example.com", auth)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("foreign origin: got %d, want 403: %s", rec.Code, rec.Body.String())
	}
	webDashB1ExactBody(t, rec, map[string]any{"error": "origin not allowed"})
	webDashB1NoLeak(t, rec, token, tenantID, "b1-origin@test.com", "device_count")

	// Foreign origin + no token: still 403, not 401 — the origin
	// refusal must not become an auth-state oracle.
	rec = webRequest(t, se, http.MethodGet, "/api/v1/web/usage", "",
		"https://evil-b1.example.com", "")
	if rec.Code != http.StatusForbidden {
		t.Fatalf("foreign origin without token: got %d, want 403: %s", rec.Code, rec.Body.String())
	}
	webDashB1ExactBody(t, rec, map[string]any{"error": "origin not allowed"})

	// The refusals did not touch the session.
	if got := webOtpStore.getSession(hashWebToken(token)); got != tenantID {
		t.Fatalf("session after origin refusal = %q, want tenant %q (not dropped)", got, tenantID)
	}

	wantUsage := map[string]any{
		"device_count":       float64(1),
		"subscription_count": float64(1),
		"max_locations":      float64(3),
		"max_pos_instances":  float64(5),
		"max_kds":            float64(2), // seeded subscription is pro
		"tier_key":           "pro",
	}

	// Allowed origin: the same token succeeds with the full usage body.
	rec = webRequest(t, se, http.MethodGet, "/api/v1/web/usage", "",
		"https://kasir.mu", auth)
	if rec.Code != http.StatusOK {
		t.Fatalf("allowed origin: got %d, want 200: %s", rec.Code, rec.Body.String())
	}
	webDashB1ExactBody(t, rec, wantUsage)

	// Missing Origin (non-browser caller): also allowed, same body.
	rec = webRequest(t, se, http.MethodGet, "/api/v1/web/usage", "", "", auth)
	if rec.Code != http.StatusOK {
		t.Fatalf("missing origin: got %d, want 200: %s", rec.Code, rec.Body.String())
	}
	webDashB1ExactBody(t, rec, wantUsage)
}

// A session whose tenant record no longer exists (deleted tenant,
// stale store entry) must be refused 401 AND dropped from the
// store, so the dead token cannot be replayed against a tenant
// recreated later. The body must not reveal the ghost tenant id.
func TestWebDashboardSessionUsage_GhostTenantSessionDropped(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	const ghostTenantID = "b1ghosttenant01"
	token := webDashB1Session(t, ghostTenantID, "b1-ghost-session-token-0001")
	if got := webOtpStore.getSession(hashWebToken(token)); got != ghostTenantID {
		t.Fatalf("precondition: session tenant = %q, want %q", got, ghostTenantID)
	}

	rec := doJSON(mux, http.MethodGet, "/api/v1/web/usage", "Bearer "+token, "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("ghost tenant: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	webDashB1ExactBody(t, rec, map[string]any{"error": "invalid or expired session"})
	if got := rec.Header().Get("WWW-Authenticate"); got != `Bearer realm="web"` {
		t.Errorf("WWW-Authenticate = %q, want %q", got, `Bearer realm="web"`)
	}
	webDashB1NoLeak(t, rec, token, ghostTenantID, "device_count")

	// The session was dropped, not merely refused this once.
	if got := webOtpStore.getSession(hashWebToken(token)); got != "" {
		t.Errorf("ghost session still in store for tenant %q, want dropped", got)
	}

	// Replay gets the same indistinguishable 401.
	rec = doJSON(mux, http.MethodGet, "/api/v1/web/usage", "Bearer "+token, "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("ghost replay: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	webDashB1ExactBody(t, rec, map[string]any{"error": "invalid or expired session"})
}

// Every arm of the KDS entitlement table, including the fail-closed
// default: unknown, empty, mis-cased, or padded tier keys grant no
// KDS screens rather than guessing an entitlement.
func TestWebDashboardSessionUsage_MaxKDSForTierTable(t *testing.T) {
	cases := []struct {
		tier string
		want int64
	}{
		{"premium", 999},
		{"enterprise", 999},
		{"pro", 2},
		{"plus", 0},
		{"free", 0},
		{"", 0},
		{"unknown-tier", 0},
		{"Premium", 0},  // tier keys are canonical lowercase; no case-fold grant
		{" premium", 0}, // padded keys are not silently repaired into a grant
		{"premium ", 0},
	}
	for _, tc := range cases {
		if got := maxKDSForTier(tc.tier); got != tc.want {
			t.Errorf("maxKDSForTier(%q) = %d, want %d", tc.tier, got, tc.want)
		}
	}
}

// Both usage queries failing must surface as an honest 500 with the
// exact generic body — never zeroed stats masquerading as a
// free/empty account, and never the underlying fault, tenant, or
// token in the response. The session survives a transient DB fault.
func TestWebDashboardSessionUsage_UsageQueryFaults500(t *testing.T) {
	for _, failFilter := range []string{"tenant_machines", "subscriptions"} {
		t.Run(failFilter, func(t *testing.T) {
			app, _ := dashboardMux(t)
			defer app.Cleanup()

			email := "b1-usage-fault-" + failFilter + "@test.com"
			tenantID, token := seedDashboardTenant(t, app, email)

			fault := &sliceQFaultApp{App: app, failFilter: failFilter}
			e, rec := sliceQEvent(fault, http.MethodGet, "/api/v1/web/usage",
				"Bearer "+token, nil)
			_ = handleWebUsage(fault)(e)

			if rec.Code != http.StatusInternalServerError {
				t.Fatalf("%s query fault: got %d, want 500: %s",
					failFilter, rec.Code, rec.Body.String())
			}
			webDashB1ExactBody(t, rec,
				map[string]any{"error": "could not load usage stats"})
			webDashB1NoLeak(t, rec, token, tenantID, email,
				errSliceQFault.Error(), "device_count", "tier_key")

			// A DB fault is not an auth failure: the session stays
			// valid so the tenant can simply retry.
			if got := webOtpStore.getSession(hashWebToken(token)); got != tenantID {
				t.Errorf("session after %s fault = %q, want tenant %q (not dropped)",
					failFilter, got, tenantID)
			}

			// And the retry against the healthy app succeeds, proving
			// the 500 was the injected fault, not the fixture.
			e, rec = sliceQEvent(app, http.MethodGet, "/api/v1/web/usage",
				"Bearer "+token, nil)
			_ = handleWebUsage(app)(e)
			if rec.Code != http.StatusOK {
				t.Fatalf("healthy retry after %s fault: got %d, want 200: %s",
					failFilter, rec.Code, rec.Body.String())
			}
		})
	}
}

// A tenant with no subscription gets the exact zeroed usage answer
// (empty tier, zero limits) rather than an error; a premium
// subscription wires max_kds=999 through the handler and a plus
// subscription wires max_kds=0 while keeping its other limits, so
// the tier table is proven end to end, not only as a unit.
func TestWebDashboardSessionUsage_UsageZerosNoSubAndTierWiring(t *testing.T) {
	t.Run("no subscription", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()

		tenant := seedLifecycleTenant(t, app, "b1-usage-nosub@test.com", "active")
		token := webDashB1Session(t, tenant.Id, "b1-usage-nosub-token-0001")

		rec := doJSON(mux, http.MethodGet, "/api/v1/web/usage", "Bearer "+token, "")
		if rec.Code != http.StatusOK {
			t.Fatalf("no-sub usage: got %d, want 200: %s", rec.Code, rec.Body.String())
		}
		webDashB1ExactBody(t, rec, map[string]any{
			"device_count":       float64(0),
			"subscription_count": float64(0),
			"max_locations":      float64(0),
			"max_pos_instances":  float64(0),
			"max_kds":            float64(0),
			"tier_key":           "",
		})
		webDashB1NoLeak(t, rec, token, tenant.Id, "b1-usage-nosub@test.com")
	})

	for _, tc := range []struct {
		tier    string
		wantKDS float64
	}{
		{"premium", 999},
		{"plus", 0},
	} {
		t.Run(tc.tier, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()

			tenant := seedLifecycleTenant(t, app,
				"b1-usage-"+tc.tier+"@test.com", "active")
			seedSubscriptionWithLimits(t, app, tenant.Id, tc.tier, "active", 4, 6, "[]")
			token := webDashB1Session(t, tenant.Id, "b1-usage-"+tc.tier+"-token-0001")

			rec := doJSON(mux, http.MethodGet, "/api/v1/web/usage", "Bearer "+token, "")
			if rec.Code != http.StatusOK {
				t.Fatalf("%s usage: got %d, want 200: %s", tc.tier, rec.Code, rec.Body.String())
			}
			webDashB1ExactBody(t, rec, map[string]any{
				"device_count":       float64(0),
				"subscription_count": float64(1),
				"max_locations":      float64(4),
				"max_pos_instances":  float64(6),
				"max_kds":            tc.wantKDS,
				"tier_key":           tc.tier,
			})
		})
	}
}
