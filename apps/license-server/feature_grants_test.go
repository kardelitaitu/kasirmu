package main

// Tests for Phase D2 server-side per-feature grant authoring:
// POST /api/v1/admin/subscriptions/{id}/feature-grants.
//
// Covers (a) admin-key auth, (b) the FIVE-key allowlist with quota-key and
// unknown-key rejection, (c) persistence to subscriptions.feature_grants plus an
// immediate re-sign (D2 amendment 2) so the grant is live on next /status, and
// (d) omitempty byte-identity of the signed payload when no grants are set.

import (
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// grantSubID seeds a tenant + active subscription and returns the subscription id.
func grantSubID(t *testing.T, app *tests.TestApp, email string) string {
	t.Helper()
	tenantID, _ := seedDashboardTenant(t, app, email)
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid}", "-starts_at", 1, 0, map[string]any{"tid": tenantID})
	if err != nil || len(subs) == 0 {
		t.Fatalf("seed sub lookup: %v", err)
	}
	return subs[0].Id
}

func TestFeatureGrants_Unauthorized_NoKey(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	subID := grantSubID(t, app, "fg-nokey@test.com")
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "", `{"grants":{"supports_analytics":true}}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestFeatureGrants_Unauthorized_WrongKey(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-wrongkey@test.com")
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer not-the-right-key", `{"grants":{"supports_analytics":true}}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestFeatureGrants_UnknownKey_Rejected(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-unknown@test.com")
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key",
		`{"grants":{"not_a_real_feature":true}}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "unknown feature key") {
		t.Fatalf("expected unknown-key message, got: %s", rec.Body.String())
	}
}

func TestFeatureGrants_QuotaKey_RejectedWithSurfaceMessage(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-quota@test.com")
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key",
		`{"grants":{"locations":true}}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "quota overrides are a separate unspecced surface") {
		t.Fatalf("expected quota-surface message, got: %s", rec.Body.String())
	}
}

func TestFeatureGrants_Success_PersistsAndResigns(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-success@test.com")

	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key",
		`{"grants":{"supports_analytics":true,"supports_cloud_sync":false}}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}

	// Persisted on the subscription record.
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	raw := sub.Get("feature_grants")
	b, _ := json.Marshal(raw)
	if !strings.Contains(string(b), "supports_analytics") || !strings.Contains(string(b), "supports_cloud_sync") {
		t.Fatalf("feature_grants not persisted: %s", string(b))
	}

	// Re-signed payload carries the features block (D2 amendment 2: not dormant).
	signedPayload := sub.GetString("signed_payload")
	if !strings.Contains(signedPayload, "\"features\"") {
		t.Fatalf("re-signed payload missing features block: %s", signedPayload)
	}
	if !strings.Contains(signedPayload, "supports_analytics") {
		t.Fatalf("re-signed payload missing grant: %s", signedPayload)
	}

	// Response body echoes the re-signed payload.
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	if body["signed_payload"] == nil || !strings.Contains(body["signed_payload"].(string), "features") {
		t.Fatalf("response missing signed_payload features: %v", body)
	}
}

func TestFeatureGrants_IdempotentRePost_SameSignedPayload(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-idem@test.com")
	body := `{"grants":{"supports_qris":true}}`

	first := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key", body)
	if first.Code != http.StatusOK {
		t.Fatalf("first expected 200, got %d: %s", first.Code, first.Body.String())
	}
	second := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key", body)
	if second.Code != http.StatusOK {
		t.Fatalf("second expected 200, got %d: %s", second.Code, second.Body.String())
	}
	var b1, b2 map[string]any
	_ = json.Unmarshal(first.Body.Bytes(), &b1)
	_ = json.Unmarshal(second.Body.Bytes(), &b2)
	if b1["signed_payload"] != b2["signed_payload"] {
		t.Fatalf("re-POST of same grants changed signed_payload (not idempotent):\n%v\n%v", b1["signed_payload"], b2["signed_payload"])
	}
}

// TestFeatureGrants_IdempotentRePost_AcrossSecondBoundary pins the
// re-POST idempotence deterministically: the stored payload is re-signed
// with an issued_at far in the past (as if the first POST landed in an
// earlier second), so a re-POST of the same grants must return that
// exact payload instead of minting a fresh issued_at. The plain
// back-to-back re-POST above only straddles a second boundary by luck.
func TestFeatureGrants_IdempotentRePost_AcrossSecondBoundary(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-idem-boundary@test.com")
	body := `{"grants":{"supports_qris":true}}`

	first := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key", body)
	if first.Code != http.StatusOK {
		t.Fatalf("first expected 200, got %d: %s", first.Code, first.Body.String())
	}

	// Backdate the stored signed payload (re-signed, so payload and
	// signature stay a consistent pair) to simulate the first POST
	// having landed in an earlier second.
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	var stored SubscriptionPayload
	if err := json.Unmarshal([]byte(sub.GetString("signed_payload")), &stored); err != nil {
		t.Fatalf("unmarshal stored payload: %v", err)
	}
	stored.IssuedAt = "2020-01-01T00:00:00Z"
	backdated, signature, err := signSubscription(stored)
	if err != nil {
		t.Fatalf("re-sign backdated payload: %v", err)
	}
	sub.Set("signed_payload", backdated)
	sub.Set("signature", signature)
	if err := app.Save(sub); err != nil {
		t.Fatalf("save backdated sub: %v", err)
	}

	second := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key", body)
	if second.Code != http.StatusOK {
		t.Fatalf("second expected 200, got %d: %s", second.Code, second.Body.String())
	}
	var b2 map[string]any
	_ = json.Unmarshal(second.Body.Bytes(), &b2)
	if b2["signed_payload"] != backdated {
		t.Fatalf("re-POST across a second boundary changed signed_payload (not idempotent):\n%v\n%v", backdated, b2["signed_payload"])
	}
}

func TestFeatureGrants_SubscriptionNotFound(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/nonexistent-id/feature-grants", "Bearer secret-admin-key",
		`{"grants":{"supports_analytics":true}}`)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("expected 404, got %d: %s", rec.Code, rec.Body.String())
	}
}

// ── Emission unit tests (no HTTP): signSubscription omitempty behaviour ──

func TestSignSubscription_FeaturesOmitempty(t *testing.T) {
	initPrivateKey(t)

	// No grants set -> payload must NOT contain a "features" key (byte-identical
	// to a pre-Phase-D payload).
	noGrants, _, err := signSubscription(SubscriptionPayload{
		TenantID: "t1", TierKey: "pro", Status: "active",
		StartsAt:   time.Now().UTC().Format(time.RFC3339),
		ExpiresAt:  time.Now().UTC().AddDate(1, 0, 0).Format(time.RFC3339),
		GraceUntil: time.Now().UTC().AddDate(1, 0, 14).Format(time.RFC3339),
		IssuedAt:   time.Now().UTC().Format(time.RFC3339),
	})
	if err != nil {
		t.Fatalf("sign failed: %v", err)
	}
	if strings.Contains(noGrants, "features") {
		t.Fatalf("expected no features key, got: %s", noGrants)
	}

	// Grants set -> payload carries only the set keys.
	withGrants, _, err := signSubscription(SubscriptionPayload{
		TenantID: "t1", TierKey: "pro", Status: "active",
		StartsAt:   time.Now().UTC().Format(time.RFC3339),
		ExpiresAt:  time.Now().UTC().AddDate(1, 0, 0).Format(time.RFC3339),
		GraceUntil: time.Now().UTC().AddDate(1, 0, 14).Format(time.RFC3339),
		IssuedAt:   time.Now().UTC().Format(time.RFC3339),
		Features:   map[string]bool{"supports_analytics": true},
	})
	if err != nil {
		t.Fatalf("sign failed: %v", err)
	}
	if !strings.Contains(withGrants, "\"features\"") || !strings.Contains(withGrants, "supports_analytics") {
		t.Fatalf("expected features block with supports_analytics, got: %s", withGrants)
	}
	if strings.Contains(withGrants, "supports_cloud_sync") {
		t.Fatalf("unexpected key in features block: %s", withGrants)
	}
}

// TestFeatureGrantsForTenant_FiltersStoredKeysToAllowlist: the admin
// endpoint validates keys on write, but the read path grafts whatever is
// persisted straight into a SIGNED payload. A row written any other way
// (PocketBase admin UI, a migration, a manual DB edit) must not be able
// to mint quota-named or unknown feature keys into that payload.
func TestFeatureGrantsForTenant_FiltersStoredKeysToAllowlist(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	subID := grantSubID(t, app, "fg-filter@test.com")
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	sub.Set("feature_grants", map[string]any{
		"supports_analytics":  true,
		"supports_cloud_sync": false,
		"locations":           true,
		"not_a_real_feature":  true,
	})
	if err := app.Save(sub); err != nil {
		t.Fatalf("save sub: %v", err)
	}

	got := featureGrantsForTenant(app, sub.GetString("tenant_id"))
	if len(got) != 2 || !got["supports_analytics"] || got["supports_cloud_sync"] {
		t.Errorf("grants = %v, want only the two allowlisted keys", got)
	}
	if _, ok := got["locations"]; ok {
		t.Errorf("quota key survived the read path into a signed payload: %v", got)
	}
}

// TestFeatureGrantsForTenant_MalformedStoredGrantsFailClosed: a stored
// grant map that cannot be parsed must not silently drop an admin's
// withhold (false) instructions and hand the tier's answer back — that
// re-enables a feature an admin deliberately turned off. Unreadable
// grants withhold every grantable feature until the row is repaired.
func TestFeatureGrantsForTenant_MalformedStoredGrantsFailClosed(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	subID := grantSubID(t, app, "fg-malformed@test.com")
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	sub.Set("feature_grants", map[string]any{"supports_cloud_sync": "yes"})
	if err := app.Save(sub); err != nil {
		t.Fatalf("save sub: %v", err)
	}

	got := featureGrantsForTenant(app, sub.GetString("tenant_id"))
	for _, k := range FeatureGrantKeys {
		v, ok := got[k]
		if !ok || v {
			t.Errorf("malformed grants: %s = %v (present %v), want explicit withhold (false)", k, v, ok)
		}
	}
}

// ── Wave-3 remainder: read-path nil arms and handler failure arms ────

// TestFeatureGrantsForTenant_EmptyUnknownAndUnsetAreNil: no tenant, no
// active subscription, and a subscription with no stored grants all mean
// "no admin instruction" (nil — the tier's own answer stands), distinct
// from the unreadable-grants case that withholds everything.
func TestFeatureGrantsForTenant_EmptyUnknownAndUnsetAreNil(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()

	if got := featureGrantsForTenant(app, ""); got != nil {
		t.Errorf("empty tenant: grants = %v, want nil", got)
	}
	if got := featureGrantsForTenant(app, "no-such-tenant"); got != nil {
		t.Errorf("unknown tenant: grants = %v, want nil", got)
	}

	subID := grantSubID(t, app, "fg-unset@test.com")
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	// Force the stored value to SQL NULL so the raw==nil arm is the one
	// exercised, not merely an empty JSON object.
	if _, err := app.DB().NewQuery(
		"UPDATE subscriptions SET feature_grants = NULL WHERE id = {:id}",
	).Bind(map[string]any{"id": subID}).Execute(); err != nil {
		t.Fatalf("null feature_grants: %v", err)
	}
	if got := featureGrantsForTenant(app, sub.GetString("tenant_id")); got != nil {
		t.Errorf("unset grants: grants = %v, want nil", got)
	}

	// A subscription lookup failure (collection absent) withholds
	// every grantable feature: unreadable is not "no instruction".
	bare, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("bare test app: %v", err)
	}
	defer bare.Cleanup()
	got := featureGrantsForTenant(bare, "tenant-1")
	for _, k := range FeatureGrantKeys {
		if v, ok := got[k]; !ok || v {
			t.Errorf("lookup failure: %s = %v (present %v), want explicit withhold (false)", k, v, ok)
		}
	}

	// Pre-D2 volume: the subscriptions collection has no feature_grants
	// field at all, so the stored value reads back nil — no instruction.
	minimal, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer minimal.Cleanup()
	tenantCol, err := minimal.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("minimal tenants: %v", err)
	}
	tenant := core.NewRecord(tenantCol)
	tenant.Set("email", "fg-pred2@test.com")
	tenant.Set("api_key", "fg-pred2-key")
	tenant.Set("status", "active")
	if err := minimal.Save(tenant); err != nil {
		t.Fatalf("save minimal tenant: %v", err)
	}
	subCol, err := minimal.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatalf("minimal subscriptions: %v", err)
	}
	minSub := core.NewRecord(subCol)
	minSub.Set("tenant_id", []string{tenant.Id})
	minSub.Set("tier_key", "pro")
	minSub.Set("status", "active")
	minSub.Set("starts_at", pastTestStartRFC3339())
	minSub.Set("expires_at", futureTestExpiryRFC3339())
	minSub.Set("signed_payload", "{}")
	minSub.Set("signature", "test")
	if err := minimal.Save(minSub); err != nil {
		t.Fatalf("save minimal sub: %v", err)
	}
	if got := featureGrantsForTenant(minimal, tenant.Id); got != nil {
		t.Errorf("pre-D2 volume: grants = %v, want nil", got)
	}

	// An explicit clear ({}) is also "no instruction" — distinct from
	// the foreign-only map that withholds everything.
	sub.Set("feature_grants", map[string]any{})
	if err := app.Save(sub); err != nil {
		t.Fatalf("save cleared grants: %v", err)
	}
	if got := featureGrantsForTenant(app, sub.GetString("tenant_id")); got != nil {
		t.Errorf("explicit clear: grants = %v, want nil", got)
	}

	// Stored grants that cannot even be serialized withhold every
	// grantable feature, like the malformed-JSON case.
	sub.Set("feature_grants", map[string]any{"supports_analytics": true})
	if err := app.Save(sub); err != nil {
		t.Fatalf("save grants: %v", err)
	}
	origMarshal := featureGrantsMarshal
	featureGrantsMarshal = func(any) ([]byte, error) { return nil, errResignDown }
	t.Cleanup(func() { featureGrantsMarshal = origMarshal })
	got = featureGrantsForTenant(app, sub.GetString("tenant_id"))
	for _, k := range FeatureGrantKeys {
		if v, ok := got[k]; !ok || v {
			t.Errorf("unreadable grants: %s = %v (present %v), want explicit withhold (false)", k, v, ok)
		}
	}
}

// TestFeatureGrantsForTenant_NoAllowlistedKeyWithholds: a stored map
// holding only foreign/quota keys is corrupt or foreign data, not an
// explicit clear (that is {}) — it withholds every grantable feature
// rather than silently dropping a possible withhold instruction.
func TestFeatureGrantsForTenant_NoAllowlistedKeyWithholds(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	subID := grantSubID(t, app, "fg-foreign@test.com")
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	sub.Set("feature_grants", map[string]any{"locations": true, "not_a_real_feature": false})
	if err := app.Save(sub); err != nil {
		t.Fatalf("save sub: %v", err)
	}

	got := featureGrantsForTenant(app, sub.GetString("tenant_id"))
	if len(got) != len(FeatureGrantKeys) {
		t.Fatalf("grants = %v, want every grantable key withheld", got)
	}
	for _, k := range FeatureGrantKeys {
		if v, ok := got[k]; !ok || v {
			t.Errorf("foreign-only grants: %s = %v (present %v), want explicit withhold (false)", k, v, ok)
		}
	}
}

// TestFeatureGrants_EmptyIDAndBadBody: a route without an {id} segment
// and malformed/absent JSON bodies are 400s before any persistence.
func TestFeatureGrants_EmptyIDAndBadBody(t *testing.T) {
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	se.Router.POST("/fg-no-id", handleAdminSetFeatureGrants(app))
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux: %v", err)
	}
	subID := grantSubID(t, app, "fg-badbody@test.com")

	rec := doJSON(mux, http.MethodPost, "/fg-no-id", "Bearer secret-admin-key",
		`{"grants":{"supports_analytics":true}}`)
	if rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "subscription id required") {
		t.Errorf("empty id: got %d %s, want 400 subscription id required", rec.Code, rec.Body.String())
	}

	rec = doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key",
		`{"grants":`)
	if rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "invalid JSON body") {
		t.Errorf("malformed JSON: got %d %s, want 400 invalid JSON body", rec.Code, rec.Body.String())
	}

	// Absent body: the router substitutes NoBody (and its middleware
	// dereferences Body), so the nil-Body arm is only reachable by
	// calling the handler with a crafted event.
	req := httptest.NewRequest(http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", nil)
	req.Body = nil
	req.Header.Set("Authorization", "Bearer secret-admin-key")
	req.SetPathValue("id", subID)
	rec = httptest.NewRecorder()
	e := &core.RequestEvent{App: app}
	e.Request = req
	e.Response = rec
	if err := handleAdminSetFeatureGrants(app)(e); err != nil {
		t.Fatalf("absent body handler: %v", err)
	}
	if rec.Code != http.StatusBadRequest || !strings.Contains(rec.Body.String(), "JSON body required") {
		t.Errorf("absent body: got %d %s, want 400 JSON body required", rec.Code, rec.Body.String())
	}
}

var errResignDown = errors.New("signing down (simulated)")

// TestFeatureGrants_ResignFailureIs500AndPersistsNothing: if the
// immediate re-sign fails the grants must not persist either — a stored
// grant the signed payload does not carry would surface at the next
// natural re-sign as a surprise change.
func TestFeatureGrants_ResignFailureIs500AndPersistsNothing(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-resignfail@test.com")

	orig := resignSignSubscription
	resignSignSubscription = func(SubscriptionPayload) (string, string, error) {
		return "", "", errResignDown
	}
	t.Cleanup(func() { resignSignSubscription = orig })

	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key",
		`{"grants":{"supports_analytics":true}}`)
	if rec.Code != http.StatusInternalServerError ||
		!strings.Contains(rec.Body.String(), "failed to re-sign subscription") {
		t.Fatalf("resign failure: got %d %s, want 500 failed to re-sign", rec.Code, rec.Body.String())
	}
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	if raw := sub.Get("feature_grants"); raw != nil {
		if b, _ := json.Marshal(raw); strings.Contains(string(b), "supports_analytics") {
			t.Errorf("grants persisted despite resign failure: %s", b)
		}
	}
}

// TestFeatureGrants_PersistFailureIs500: a DB failure on the final save
// is a generic 500, not a 200 claiming grants that were never stored.
func TestFeatureGrants_PersistFailureIs500(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-persistfail@test.com")

	app.OnRecordUpdateExecute("subscriptions").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced subscription save failure")
	})
	rec := doJSON(mux, http.MethodPost,
		"/api/v1/admin/subscriptions/"+subID+"/feature-grants", "Bearer secret-admin-key",
		`{"grants":{"supports_analytics":true}}`)
	if rec.Code != http.StatusInternalServerError ||
		!strings.Contains(rec.Body.String(), "failed to persist feature grants") {
		t.Errorf("persist failure: got %d %s, want 500 failed to persist", rec.Code, rec.Body.String())
	}
}

// TestEnsureFeatureGrantsField_MigrationArms: the boot migration errors
// when the subscriptions collection is absent, adds the field to a
// pre-D2 volume, is a no-op once present, and surfaces a save failure
// instead of booting with an endpoint that cannot persist grants.
func TestEnsureFeatureGrantsField_MigrationArms(t *testing.T) {
	bare, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("bare test app: %v", err)
	}
	defer bare.Cleanup()
	if err := ensureFeatureGrantsField(bare); err == nil ||
		!strings.Contains(err.Error(), "subscriptions collection not found") {
		t.Errorf("missing collection: err = %v, want subscriptions collection not found", err)
	}

	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer app.Cleanup()
	if err := ensureFeatureGrantsField(app); err != nil {
		t.Fatalf("add field: %v", err)
	}
	col, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatalf("find subscriptions: %v", err)
	}
	if col.Fields.GetByName("feature_grants") == nil {
		t.Fatal("feature_grants field was not added")
	}
	if err := ensureFeatureGrantsField(app); err != nil {
		t.Errorf("second run must be a no-op, got: %v", err)
	}

	app2, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer app2.Cleanup()
	app2.OnCollectionUpdateExecute().BindFunc(func(e *core.CollectionEvent) error {
		return errors.New("forced collection save failure")
	})
	if err := ensureFeatureGrantsField(app2); err == nil ||
		!strings.Contains(err.Error(), "failed to add feature_grants field") {
		t.Errorf("save failure: err = %v, want failed to add feature_grants field", err)
	}
}

// TestFeatureGrants_SerializesOnTenantLockAndKeepsFreshFields: the
// handler saves the whole subscription record and re-signs from its
// fields, so it must serialize on the per-tenant lock admin
// renew/tier-override and tenant-facing renew/pause/resume hold, and
// re-fetch the subscription under it. Fetching unlocked let a
// concurrent subscription write (renewal expiry, tier quotas, pause)
// land between fetch and save and be overwritten by the stale
// snapshot — and the re-signed payload then enshrined the stale
// values. Mirrors TestAdminGrantSubscription_SerializesOnTenantLock*.
func TestFeatureGrants_SerializesOnTenantLockAndKeepsFreshFields(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-lock@test.com")
	seed, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("seed sub lookup: %v", err)
	}
	tenantID := seed.GetString("tenant_id")
	if tenantID == "" {
		t.Fatal("seed subscription has no tenant_id")
	}

	unlock := tenantLocks.lock(tenantID)
	type result struct {
		code int
		body string
	}
	done := make(chan result, 1)
	go func() {
		rec := doJSON(mux, http.MethodPost,
			"/api/v1/admin/subscriptions/"+subID+"/feature-grants",
			"Bearer secret-admin-key",
			`{"grants":{"supports_analytics":true}}`)
		done <- result{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("feature-grants completed (%d: %s) while tenant lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// A concurrent subscription write lands under the lock (the
	// shape of a tier-override quota change).
	fresh, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		unlock()
		t.Fatalf("fresh sub lookup: %v", err)
	}
	fresh.Set("max_stores", 77)
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land concurrent quota edit: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200 after lock released, got %d: %s", r.code, r.body)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("feature-grants did not complete after tenant lock released")
	}

	got, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("reload sub: %v", err)
	}
	if got.GetInt("max_stores") != 77 {
		t.Errorf("max_stores = %d, want 77 (fresh quota edit kept, not stale snapshot)", got.GetInt("max_stores"))
	}
	if payload := got.GetString("signed_payload"); !strings.Contains(payload, `"max_locations":77`) {
		t.Errorf("signed_payload does not carry fresh max_locations 77: %s", payload)
	}
	if b, _ := json.Marshal(got.Get("feature_grants")); !strings.Contains(string(b), "supports_analytics") {
		t.Errorf("feature_grants not persisted: %s", b)
	}
}

// Unknown/future subscription statuses must fail closed on the
// feature-grants authoring path, mirroring the tier-override/renew
// refusal (admin_dashboard.go) and mapPaddleStatus: this handler had
// no status gate at all, so a row carrying an unrecognised status
// (future schema value such as "suspended"/"canceled", a
// legacy/imported row, or empty) was persisted with admin grants and
// immediately RE-SIGNED into a fresh signed payload carrying those
// grants -- minting a signed entitlement artefact for a status nobody
// has mapped. Known statuses keep their current behaviour (grants on
// grace_period are live through the grace window). The unknown status
// is written by direct SQL because the PocketBase select field would
// refuse it on Save -- exactly the future-schema/legacy-row shape the
// guard exists for.
func TestFeatureGrants_RefusesUnknownSubscriptionStatus(t *testing.T) {
	for _, tc := range []struct{ name, status string }{
		{"suspended", "suspended"},
		{"canceled", "canceled"},
		{"empty", ""},
	} {
		t.Run(tc.name, func(t *testing.T) {
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
			subID := grantSubID(t, app, "fg-unknown-status-"+tc.name+"@test.com")

			sub, err := app.FindRecordById("subscriptions", subID)
			if err != nil {
				t.Fatalf("seed sub lookup: %v", err)
			}
			signedBefore := sub.GetString("signed_payload")
			if _, err := app.DB().NewQuery(
				"UPDATE subscriptions SET status = {:status} WHERE id = {:id}",
			).Bind(map[string]any{"status": tc.status, "id": subID}).Execute(); err != nil {
				t.Fatalf("write unknown status %q: %v", tc.status, err)
			}

			rec := doJSON(mux, http.MethodPost,
				"/api/v1/admin/subscriptions/"+subID+"/feature-grants",
				"Bearer secret-admin-key", `{"grants":{"supports_analytics":true}}`)
			if rec.Code != http.StatusConflict {
				t.Fatalf("feature-grants on unknown-status (%q) sub: expected 409, got %d: %s",
					tc.status, rec.Code, rec.Body.String())
			}

			got, err := app.FindRecordById("subscriptions", subID)
			if err != nil {
				t.Fatalf("reload sub: %v", err)
			}
			if got.GetString("status") != tc.status {
				t.Errorf("status = %q, want unchanged %q", got.GetString("status"), tc.status)
			}
			if b, _ := json.Marshal(got.Get("feature_grants")); strings.Contains(string(b), "supports_analytics") {
				t.Errorf("feature_grants persisted by refused request: %s", b)
			}
			if got.GetString("signed_payload") != signedBefore {
				t.Errorf("signed_payload re-signed by refused feature-grants request")
			}
		})
	}
}

// TestFeatureGrantsForTenant_GraceAndPausedSubsStillGraft: the graft
// lookup filtered status='active' only, but the re-sign sites that call
// it run while the subscription being re-signed is NOT active in the
// DB: admin renew reactivates a grace_period row in memory and grafts
// before Save, and resume grafts while the row is still paused. Both
// silently dropped the admin's grants from the freshly signed payload
// -- including withhold (false) instructions, re-enabling a feature an
// admin deliberately turned off until some later re-sign. Grace and
// paused are live states of the current subscription, so their grants
// must graft; a revoked subscription's grants must not resurrect.
func TestFeatureGrantsForTenant_GraceAndPausedSubsStillGraft(t *testing.T) {
	for _, tc := range []struct {
		name   string
		status string
		want   bool
	}{
		{"grace_period", "grace_period", true},
		{"paused", "paused", true},
		{"revoked", "revoked", false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			app, _ := dashboardMux(t)
			defer app.Cleanup()
			subID := grantSubID(t, app, "fg-graft-"+tc.name+"@test.com")
			sub, err := app.FindRecordById("subscriptions", subID)
			if err != nil {
				t.Fatalf("find sub: %v", err)
			}
			sub.Set("feature_grants", map[string]any{
				"supports_analytics":  true,
				"supports_cloud_sync": false,
			})
			sub.Set("status", tc.status)
			if err := app.Save(sub); err != nil {
				t.Fatalf("save %s sub: %v", tc.status, err)
			}

			got := featureGrantsForTenant(app, sub.GetString("tenant_id"))
			if !tc.want {
				if got != nil {
					t.Errorf("%s sub: grants = %v, want nil (no resurrection)", tc.status, got)
				}
				return
			}
			if len(got) != 2 || !got["supports_analytics"] {
				t.Errorf("%s sub: grants = %v, want analytics grant carried", tc.status, got)
			}
			if v, ok := got["supports_cloud_sync"]; !ok || v {
				t.Errorf("%s sub: cloud_sync = %v (present %v), want explicit withhold carried", tc.status, v, ok)
			}
		})
	}
}

// TestRenew_CopiesFeatureGrantsToNewSubscriptionRow: tenant renew
// grafted admin feature grants into the signed payload but never set
// feature_grants on the NEW subscription row, then expired the old
// row. The next graft (resume/webhook/status re-sign) reads the most
// recent live row -- the new one, with no grants -- so the admin's
// grant AND withhold instructions silently vanished one renewal
// later. Renewal is a continuation of the same subscription, so the
// persisted grants must move to the replacement row.
func TestRenew_CopiesFeatureGrantsToNewSubscriptionRow(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedTenant(t, app, "rnwgrantcopy001", "rnwgrantkey0001", "active")
	seedSubscription(t, app, "rnwgrantcopy001", "pro", "active")
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid} && status = 'active'", "-starts_at", 1, 0,
		map[string]any{"tid": "rnwgrantcopy001"})
	if err != nil || len(subs) == 0 {
		t.Fatalf("seed sub lookup: %v", err)
	}
	subs[0].Set("feature_grants", map[string]any{
		"supports_analytics":  true,
		"supports_cloud_sync": false,
	})
	if err := app.Save(subs[0]); err != nil {
		t.Fatalf("save grants on seed sub: %v", err)
	}
	seedLicenseKey(t, app, "OZ-RNW-GRANT-01", "pro", "unused", futureTestExpiryRFC3339())

	rec := doJSON(mux, http.MethodPost, "/api/v1/license/renew",
		"Bearer rnwgrantkey0001",
		`{"tenant_id":"rnwgrantcopy001","key":"OZ-RNW-GRANT-01"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("renew: got %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "supports_analytics") {
		t.Errorf("renew payload missing grafted grant: %s", rec.Body.String())
	}

	active, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid} && status = 'active'", "-starts_at", 10, 0,
		map[string]any{"tid": "rnwgrantcopy001"})
	if err != nil {
		t.Fatalf("active sub lookup: %v", err)
	}
	if len(active) != 1 {
		t.Fatalf("active subs after renew = %d, want exactly 1", len(active))
	}
	raw, _ := json.Marshal(active[0].Get("feature_grants"))
	if !strings.Contains(string(raw), "supports_analytics") ||
		!strings.Contains(string(raw), "supports_cloud_sync") {
		t.Errorf("new subscription row feature_grants = %s, want grant+withhold copied", string(raw))
	}
	got := featureGrantsForTenant(app, "rnwgrantcopy001")
	if len(got) != 2 || !got["supports_analytics"] {
		t.Errorf("grants after renew = %v, want analytics grant still grafting", got)
	}
	if v, ok := got["supports_cloud_sync"]; !ok || v {
		t.Errorf("cloud_sync after renew = %v (present %v), want explicit withhold still grafting", v, ok)
	}
}

// TestFeatureGrants_MissingOrNullGrantsRefusedNotClear: an explicit
// clear is {"grants":{}}. A body with the grants field missing, null, or
// misspelled ({"grant":...}) carries NO instruction — it must refuse
// rather than silently clear every grant AND withhold, which would
// re-enable a feature an admin deliberately turned off. A null value
// for one key is likewise not a bool instruction: Go's decoder would
// read it as false (a withhold the admin never asked for).
func TestFeatureGrants_MissingOrNullGrantsRefusedNotClear(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-missing@test.com")
	url := "/api/v1/admin/subscriptions/" + subID + "/feature-grants"

	rec := doJSON(mux, http.MethodPost, url, "Bearer secret-admin-key",
		`{"grants":{"supports_analytics":true,"supports_cloud_sync":false}}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("seed grants: got %d: %s", rec.Code, rec.Body.String())
	}
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	seededPayload := sub.GetString("signed_payload")

	for _, tc := range []struct{ name, body string }{
		{"missing field", `{}`},
		{"null grants", `{"grants":null}`},
		{"misspelled field", `{"grant":{"supports_analytics":true}}`},
		{"null value", `{"grants":{"supports_qris":null}}`},
	} {
		rec := doJSON(mux, http.MethodPost, url, "Bearer secret-admin-key", tc.body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s: got %d (%s), want 400 refusal, not a silent clear/withhold",
				tc.name, rec.Code, rec.Body.String())
		}
		sub, err := app.FindRecordById("subscriptions", subID)
		if err != nil {
			t.Fatalf("find sub after %s: %v", tc.name, err)
		}
		raw, _ := json.Marshal(sub.Get("feature_grants"))
		if !strings.Contains(string(raw), "supports_cloud_sync") {
			t.Errorf("%s: stored grants = %s, want seeded grant+withhold untouched", tc.name, raw)
		}
		if sub.GetString("signed_payload") != seededPayload {
			t.Errorf("%s: signed_payload changed by refused request", tc.name)
		}
	}

	// All-false is a real instruction (withhold everything), distinct
	// from a clear: it persists and signs explicit false entries.
	rec = doJSON(mux, http.MethodPost, url, "Bearer secret-admin-key",
		`{"grants":{"supports_qris":false,"supports_analytics":false,"supports_loyalty":false,"supports_daily_dashboard":false,"supports_cloud_sync":false}}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("all-false: got %d: %s", rec.Code, rec.Body.String())
	}
	sub, err = app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub after all-false: %v", err)
	}
	if !strings.Contains(sub.GetString("signed_payload"), `"supports_qris":false`) {
		t.Errorf("all-false payload missing explicit withhold: %s", sub.GetString("signed_payload"))
	}
	if got := featureGrantsForTenant(app, sub.GetString("tenant_id")); len(got) != len(FeatureGrantKeys) {
		t.Errorf("all-false reader grants = %v, want every key present", got)
	}

	// Explicit clear still works: {} is the one spelling that drops
	// every instruction and returns the tier's own answer.
	rec = doJSON(mux, http.MethodPost, url, "Bearer secret-admin-key", `{"grants":{}}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("explicit clear: got %d: %s", rec.Code, rec.Body.String())
	}
	sub, err = app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub after clear: %v", err)
	}
	if strings.Contains(sub.GetString("signed_payload"), `"features"`) {
		t.Errorf("cleared payload still carries features block: %s", sub.GetString("signed_payload"))
	}
	if got := featureGrantsForTenant(app, sub.GetString("tenant_id")); got != nil {
		t.Errorf("cleared reader grants = %v, want nil (no instruction)", got)
	}
}

// Strict body shape: only the exact {"grants":{...}} spelling may
// mutate entitlements. An unknown extra field (e.g. expires_at, which
// an operator would believe time-limits the grant) used to be ignored
// while the grant persisted permanently, a case-variant "Grants" key
// matched only by encoding/json's case-insensitive fallback, a second
// trailing JSON object was never read (so a trailing clear silently
// did not happen), and duplicate keys resolved by decoder accident -- a
// duplicated "grants" merged into one map instead of either
// instruction, and a duplicated feature key silently picked one of
// two conflicting instructions. A grants value that is not an object
// (a list of feature keys, a string grant value) and an empty body
// likewise refuse instead of being read as a clear or a no-op. Such
// bodies must refuse 400, name the offending field, and write nothing. Mirrors the license-addons /
// set-region strict-field refusals.
func TestFeatureGrants_UnknownCaseVariantTrailingOrDuplicateFieldRefuses(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	subID := grantSubID(t, app, "fg-strict@test.com")
	url := "/api/v1/admin/subscriptions/" + subID + "/feature-grants"

	rec := doJSON(mux, http.MethodPost, url, "Bearer secret-admin-key",
		`{"grants":{"supports_analytics":true,"supports_cloud_sync":false}}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("seed grants: got %d: %s", rec.Code, rec.Body.String())
	}
	sub, err := app.FindRecordById("subscriptions", subID)
	if err != nil {
		t.Fatalf("find sub: %v", err)
	}
	seededPayload := sub.GetString("signed_payload")

	for _, tc := range []struct{ name, body, want string }{
		{"unknown expiry field", "{\"grants\":{\"supports_qris\":true},\"expires_at\":\"" + futureTestDate() + "\"}", "expires_at"},
		{"unknown tenant field", `{"grants":{"supports_qris":true},"tenant_id":"other"}`, "tenant_id"},
		{"case-variant Grants", `{"Grants":{"supports_qris":true}}`, "Grants"},
		{"case-variant GRANTS", `{"GRANTS":{"supports_qris":true}}`, "GRANTS"},
		{"trailing clear object", `{"grants":{"supports_qris":true}} {"grants":{}}`, "invalid JSON body"},
		{"trailing garbage", `{"grants":{"supports_qris":true}} garbage`, "invalid JSON body"},
		{"duplicate grants clears", `{"grants":{"supports_qris":true},"grants":{}}`, "duplicate"},
		{"duplicate feature key", `{"grants":{"supports_qris":true,"supports_qris":false}}`, "duplicate"},
		{"grants as array of keys", `{"grants":["supports_qris"]}`, "invalid JSON body"},
		{"grant value as string", `{"grants":{"supports_qris":"yes"}}`, "invalid JSON body"},
		{"empty body", ``, "invalid JSON body"},
	} {
		rec := doJSON(mux, http.MethodPost, url, "Bearer secret-admin-key", tc.body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s: got %d (%s), want 400 refusal, not a mutation on a misread body",
				tc.name, rec.Code, rec.Body.String())
		} else if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("%s: refusal %s does not name %q", tc.name, rec.Body.String(), tc.want)
		}
		sub, err := app.FindRecordById("subscriptions", subID)
		if err != nil {
			t.Fatalf("find sub after %s: %v", tc.name, err)
		}
		raw, _ := json.Marshal(sub.Get("feature_grants"))
		if !strings.Contains(string(raw), "supports_cloud_sync") ||
			strings.Contains(string(raw), "supports_qris") {
			t.Errorf("%s: stored grants = %s, want seeded grant+withhold untouched", tc.name, raw)
		}
		if sub.GetString("signed_payload") != seededPayload {
			t.Errorf("%s: signed_payload changed by refused request", tc.name)
		}
	}

	// The exact valid spelling still mutates.
	rec = doJSON(mux, http.MethodPost, url, "Bearer secret-admin-key",
		`{"grants":{"supports_qris":true}}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("valid body: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
}
