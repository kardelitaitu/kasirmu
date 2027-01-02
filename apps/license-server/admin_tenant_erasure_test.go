package main

// Erasure-completeness tests for DELETE /admin/tenants/{id} (Wave 3).
//
// The cascade used to delete only machines/subscriptions, unlink license
// keys, and drop web sessions — leaving identity links, identity audit
// rows, trial registrations/claims, trial email logs, enterprise codes,
// checkout intents, region audit rows, build-integrity rows, and
// tenant-linked revenue rows behind. These tests seed one row of every
// tenant-referencing collection (by tenant id AND by email, where a
// collection carries both) plus a control tenant whose rows must survive,
// then pin the retention split: identity/trial/session/machine/
// subscription rows are deleted; revenue rows and license keys are kept
// as the financial audit trail with tenant linkage and identifying notes
// anonymized (docs/security/data-residency-and-retention.md §4, website
// privacy §7 legal-obligation retention).

import (
	"bytes"
	"encoding/json"
	"log"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// seedErasureRecord saves one record in collection with the given fields.
func seedErasureRecord(t *testing.T, app core.App, collection string, fields map[string]any) *core.Record {
	t.Helper()
	col, err := app.FindCollectionByNameOrId(collection)
	if err != nil {
		t.Fatalf("collection %s: %v", collection, err)
	}
	rec := core.NewRecord(col)
	for k, v := range fields {
		rec.Set(k, v)
	}
	if err := app.Save(rec); err != nil {
		t.Fatalf("save %s: %v", collection, err)
	}
	return rec
}

func countWhere(t *testing.T, app core.App, collection, filter string, params map[string]any) int {
	t.Helper()
	rows, err := app.FindRecordsByFilter(collection, filter, "", 0, 0, params)
	if err != nil {
		t.Fatalf("query %s: %v", collection, err)
	}
	return len(rows)
}

// seedErasureIdentityRows seeds identity link + audit rows for the
// erased tenant (by tenant, by email-only, by subject-only) and the
// control tenant.
func seedErasureIdentityRows(t *testing.T, app core.App, email, tenantID, otherID string) {
	t.Helper()
	// Identity link + audit rows (by tenant, by email-only, by subject-only).
	seedErasureRecord(t, app, identityCollection, map[string]any{
		"provider": providerGoogle, "subject": "subject-erase-1",
		"email_at_provider": email, "tenant": tenantID,
	})
	seedErasureRecord(t, app, identityEventCollection, map[string]any{
		"provider": providerGoogle, "subject": "subject-erase-1",
		"email_at_provider": email, "outcome": string(IdentityLinked), "tenant": tenantID,
	})
	seedErasureRecord(t, app, identityEventCollection, map[string]any{
		"provider": providerGoogle, "subject": "subject-erase-2",
		"email_at_provider": email, "outcome": string(IdentityRefusedUnverified),
	})
	seedErasureRecord(t, app, identityEventCollection, map[string]any{
		"provider": providerGoogle, "subject": "subject-erase-1",
		"email_at_provider": "renamed-elsewhere@test.com", "outcome": string(IdentityBound),
	})
	seedErasureRecord(t, app, identityCollection, map[string]any{
		"provider": providerGoogle, "subject": "subject-keep-1",
		"email_at_provider": "keep-me@test.com", "tenant": otherID,
	})
}

// seedErasureTrialRows seeds trial registration/claim/email-log rows
// for the erased tenant and a control claim for the other tenant.
func seedErasureTrialRows(t *testing.T, app core.App, email, tenantID, otherID string, sub *core.Record) {
	t.Helper()
	// Trial rows: registration by tenant; claims by tenant and by email-only.
	seedErasureRecord(t, app, "trial_registrations", map[string]any{
		"hardware_fingerprint": "hw-erase-1", "first_seen_at": "2026-01-01T00:00:00Z",
		"trial_expires_at": "2026-01-15T00:00:00Z", "platform": "linux",
		"app_version": "0.0.43", "tenant_id": tenantID, "ip_address": "203.0.113.9",
	})
	seedErasureRecord(t, app, "trial_claims", map[string]any{
		"claim_hash": strings.Repeat("a", 64), "email": email, "device_id": "dev-erase-1",
		"tenant_id": tenantID, "claim_count": 1,
		"first_claimed_at": "2026-01-01T00:00:00Z", "last_claimed_at": "2026-01-01T00:00:00Z",
	})
	seedErasureRecord(t, app, "trial_claims", map[string]any{
		"claim_hash": strings.Repeat("b", 64), "email": email, "device_id": "dev-erase-2",
		"claim_count":      2,
		"first_claimed_at": "2026-01-02T00:00:00Z", "last_claimed_at": "2026-01-02T00:00:00Z",
	})
	seedErasureRecord(t, app, "trial_claims", map[string]any{
		"claim_hash": strings.Repeat("c", 64), "email": "keep-me@test.com", "device_id": "dev-keep-1",
		"tenant_id": otherID, "claim_count": 1,
		"first_claimed_at": "2026-01-01T00:00:00Z", "last_claimed_at": "2026-01-01T00:00:00Z",
	})
	seedErasureRecord(t, app, "trial_email_log", map[string]any{
		"subscription": sub.Id, "day_offset": 7, "sent_at": "2026-01-08T00:00:00Z",
	})
}

// seedErasureOpsRows seeds the enterprise approval code, checkout
// intent, region audit, and build-integrity rows for the tenant.
func seedErasureOpsRows(t *testing.T, app core.App, email, tenantID string) {
	t.Helper()
	// Enterprise approval code issued to the tenant email.
	seedErasureRecord(t, app, "enterprise_approvals", map[string]any{
		"code": "ENT-ERASE-0001", "email": email, "prospect_name": "Erase Prospect",
		"status": "redeemed", "created_by": "sales",
	})

	// Checkout intent, region audit, build-integrity report + alert state.
	seedErasureRecord(t, app, midtransCheckoutIntentCollection, map[string]any{
		"order_id": "order-erase-1", "tenant_id": tenantID, "tier_key": "pro",
		"period": "month", "gross_amount": "99000", "status": "settled",
		"transaction_id": "txn-erase-1",
	})
	seedErasureRecord(t, app, tenantRegionEventsCollection, map[string]any{
		"tenant_id": tenantID, "actor": lifecycleNonAdminEmail,
		"from_region": "id", "to_region": "sg", "reason": "move for " + email,
	})
	seedErasureRecord(t, app, buildIntegrityCollection, map[string]any{
		"tenant_id": tenantID, "machine_id": "mach-1",
		"reported_fingerprint": strings.Repeat("d", 64),
		"verdict":              buildVerdictMismatch, "pinned_count": 3,
	})
	seedErasureRecord(t, app, buildIntegrityAlertStateCollection, map[string]any{
		"tenant_id": tenantID, "condition": buildVerdictMismatch,
		"last_alert_at": "2026-01-03T00:00:00Z",
	})
}

// seedErasureRevenueRows seeds the retained financial rows for the
// erased tenant plus a control revenue row, returning the erased
// tenant's revenue event and adjustment.
func seedErasureRevenueRows(t *testing.T, app core.App, email, tenantID, otherID string) (rev, adj *core.Record) {
	t.Helper()
	// Revenue: retained for tax/audit, linkage + identifying notes anonymized.
	rev = seedErasureRecord(t, app, "revenue_events", map[string]any{
		"tenant_id": tenantID, "event_id": "evt-erase-1", "provider": "midtrans",
		"amount_idr": 99000, "currency": "IDR", "tier_key": "pro",
		"subscription_id": "midtrans-sub-erase", "notes": "paid by " + email,
	})
	adj = seedErasureRecord(t, app, "revenue_adjustments", map[string]any{
		"tenant_id": tenantID, "event_id": "adj-erase-1", "provider": "midtrans",
		"kind": "refund", "amount_idr": 99000, "currency": "IDR",
		"notes": "refund to " + email + " tenant " + tenantID,
	})
	seedErasureRecord(t, app, "revenue_events", map[string]any{
		"tenant_id": otherID, "event_id": "evt-keep-1", "provider": "midtrans",
		"amount_idr": 49000, "currency": "IDR", "tier_key": "plus",
	})
	return rev, adj
}

// seedErasureLockoutRow seeds the persisted login-lockout row for
// the email (raw table, not a collection).
func seedErasureLockoutRow(t *testing.T, app core.App, email string) {
	t.Helper()
	// Persisted login-lockout row for the email (raw table, not a collection).
	if _, err := app.DB().NewQuery(
		`CREATE TABLE IF NOT EXISTS rate_limit_login_lockouts (
		key TEXT PRIMARY KEY, count INTEGER NOT NULL,
		last_attempt TEXT NOT NULL, lockout_until TEXT)`,
	).Execute(); err != nil {
		t.Fatalf("create lockout table: %v", err)
	}
	if _, err := app.DB().NewQuery(
		`INSERT INTO rate_limit_login_lockouts (key, count, last_attempt, lockout_until)
	 VALUES ({:key}, 3, {:last}, '')`,
	).Bind(map[string]any{"key": loginLockoutKey(email), "last": time.Now().UTC().Format(time.RFC3339)}).Execute(); err != nil {
		t.Fatalf("seed lockout row: %v", err)
	}
}

// seedErasureInMemoryState seeds the in-memory OTP code, exchange
// code, pairing session, lockout, and email-keyed window limiter,
// returning the exchange code.
func seedErasureInMemoryState(t *testing.T, email, tenantID string) string {
	t.Helper()
	// In-memory state: OTP code, exchange code, pairing session, lockout,
	// email-keyed window limiter.
	webOtpStore.storeCode(email, "hash-erase")
	exchangeCode, err := webExchangeStore.mint(tenantID, "", time.Now(), time.Now().Add(time.Hour))
	if err != nil {
		t.Fatalf("mint exchange code: %v", err)
	}
	if !globalPairingStore.put(&pairingSession{
		Code: "ERAS-0001", PollToken: "test-poll-erase-token", MachineID: "mach-1", // skipcq: SCT-1000, SCT-A000 -- obviously fake test fixture, not a real credential
		CreatedAt: time.Now(), ExpiresAt: time.Now().Add(10 * time.Minute),
		Status: "claimed", TenantID: tenantID, Email: email,
	}) {
		t.Fatal("seed pairing session")
	}
	recordLoginFailure(email)
	otpRequestLimiter.allow(email)
	return exchangeCode
}

// erasureCascadeFixture carries the seeded tenants and records the
// erasure-completeness assertions inspect after the delete.
type erasureCascadeFixture struct {
	tenantID, otherID, token, exchangeCode string
	sub, key, rev, adj                     *core.Record
}

// seedErasureCascade seeds one row of every tenant-referencing
// collection for the erased tenant plus control rows for the other
// tenant, and returns the fixture the assertions check.
func seedErasureCascade(t *testing.T, app *tests.TestApp, email string) erasureCascadeFixture {
	t.Helper()
	tenantID, _ := seedDashboardTenant(t, app, email)
	otherID, _ := seedDashboardTenant(t, app, "keep-me@test.com")
	// seedDashboardTenant's token is shared across tenants, so mint a
	// session bound to the erased tenant explicitly.
	token := "erase-session-token"
	webOtpStore.createSession(hashWebToken(token), tenantID)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	sub := findSubFor(t, app, tenantID)
	if sub == nil {
		t.Fatal("precondition: subscription seeded")
	}
	if err := ensureTrialEmailLogCollection(app); err != nil {
		t.Fatalf("ensureTrialEmailLogCollection: %v", err)
	}
	// License key: kept, unlinked, identifying notes scrubbed.
	key := seedErasureRecord(t, app, "license_keys", map[string]any{
		"key": "OZ-PRO-ERAS-ERAS-ERAS-ERAS", "tier_key": "pro", "status": "activated",
		"expires_at": futureTestExpiryRFC3339(), "activated_by": tenantID,
		"notes": "Enterprise trial; tenant " + tenantID + "; contact " + email,
	})
	seedErasureIdentityRows(t, app, email, tenantID, otherID)
	seedErasureTrialRows(t, app, email, tenantID, otherID, sub)
	seedErasureOpsRows(t, app, email, tenantID)
	rev, adj := seedErasureRevenueRows(t, app, email, tenantID, otherID)
	seedErasureLockoutRow(t, app, email)
	exchangeCode := seedErasureInMemoryState(t, email, tenantID)
	return erasureCascadeFixture{
		tenantID: tenantID, otherID: otherID, token: token,
		exchangeCode: exchangeCode, sub: sub, key: key, rev: rev, adj: adj,
	}
}

// assertErasureResponseCounts pins the per-collection counts in the
// delete response body.
func assertErasureResponseCounts(t *testing.T, body map[string]any) {
	t.Helper()
	for field, want := range map[string]float64{
		"machines": 1, "subscriptions": 1, "keys_unlinked": 1, "sessions_dropped": 1,
		"identities": 1, "identity_events": 3, "trial_registrations": 1,
		"trial_claims": 2, "trial_email_logs": 1, "enterprise_approvals": 1,
		"checkout_intents": 1, "region_events": 1, "build_integrity_reports": 1,
		"build_integrity_alerts": 1, "revenue_events_anonymized": 1,
		"revenue_adjustments_anonymized": 1,
	} {
		if body[field] != want {
			t.Errorf("response %s = %v, want %v (body %v)", field, body[field], want, body)
		}
	}
}

// assertErasureDeletedCollections checks no deleted collection still
// holds a row referencing the erased tenant or email.
func assertErasureDeletedCollections(t *testing.T, app core.App, email, tenantID string, sub *core.Record) {
	t.Helper()
	// Deleted collections: no row may still reference the tenant or email.
	for _, check := range []struct {
		collection, filter string
		params             map[string]any
	}{
		{"tenants", "email = {:v}", map[string]any{"v": email}},
		{"tenant_machines", "tenant_id = {:v}", map[string]any{"v": tenantID}},
		{"subscriptions", "tenant_id = {:v}", map[string]any{"v": tenantID}},
		{identityCollection, "tenant = {:v}", map[string]any{"v": tenantID}},
		{identityEventCollection, "tenant = {:v} || email_at_provider = {:e} || subject = 'subject-erase-1'",
			map[string]any{"v": tenantID, "e": email}},
		{"trial_registrations", "tenant_id = {:v}", map[string]any{"v": tenantID}},
		{"trial_claims", "tenant_id = {:v} || email = {:e}", map[string]any{"v": tenantID, "e": email}},
		{"trial_email_log", "subscription = {:v}", map[string]any{"v": sub.Id}},
		{"enterprise_approvals", "email = {:v}", map[string]any{"v": email}},
		{midtransCheckoutIntentCollection, "tenant_id = {:v}", map[string]any{"v": tenantID}},
		{tenantRegionEventsCollection, "tenant_id = {:v}", map[string]any{"v": tenantID}},
		{buildIntegrityCollection, "tenant_id = {:v}", map[string]any{"v": tenantID}},
		{buildIntegrityAlertStateCollection, "tenant_id = {:v}", map[string]any{"v": tenantID}},
	} {
		if n := countWhere(t, app, check.collection, check.filter, check.params); n != 0 {
			t.Errorf("%s still holds %d row(s) for the erased tenant", check.collection, n)
		}
	}
}

// assertErasureControlTenant checks the control tenant's rows survive.
func assertErasureControlTenant(t *testing.T, app core.App, otherID string) {
	t.Helper()
	// Control tenant untouched.
	if n := countWhere(t, app, identityCollection, "tenant = {:v}", map[string]any{"v": otherID}); n != 1 {
		t.Errorf("control identity rows = %d, want 1", n)
	}
	if n := countWhere(t, app, "trial_claims", "tenant_id = {:v}", map[string]any{"v": otherID}); n != 1 {
		t.Errorf("control trial_claims = %d, want 1", n)
	}
	if n := countWhere(t, app, "revenue_events", "tenant_id = {:v}", map[string]any{"v": otherID}); n != 1 {
		t.Errorf("control revenue_events = %d, want 1", n)
	}
}

// assertErasureRetainedKey checks the license key survives unlinked
// with identifying notes scrubbed.
func assertErasureRetainedKey(t *testing.T, app core.App, email, tenantID string, key *core.Record) {
	t.Helper()
	// Retained financial rows: present, amounts intact, linkage anonymized.
	keptKey, err := app.FindRecordById("license_keys", key.Id)
	if err != nil {
		t.Fatalf("license key must survive: %v", err)
	}
	if len(keptKey.GetStringSlice("activated_by")) != 0 {
		t.Errorf("activated_by not cleared: %v", keptKey.GetStringSlice("activated_by"))
	}
	if notes := keptKey.GetString("notes"); strings.Contains(notes, email) || strings.Contains(notes, tenantID) {
		t.Errorf("license key notes still identify the tenant: %q", notes)
	}
}

// assertErasureRetainedRevenue checks the revenue rows are retained
// with amounts intact and linkage/notes anonymized.
func assertErasureRetainedRevenue(t *testing.T, app core.App, email, tenantID string, rev, adj *core.Record) {
	t.Helper()
	keptRev, err := app.FindRecordById("revenue_events", rev.Id)
	if err != nil {
		t.Fatalf("revenue event must be retained: %v", err)
	}
	if got := keptRev.GetString("tenant_id"); got != "" {
		t.Errorf("revenue tenant_id = %q, want anonymized empty", got)
	}
	if got := keptRev.GetString("subscription_id"); got != "" {
		t.Errorf("revenue subscription_id = %q, want anonymized empty", got)
	}
	if notes := keptRev.GetString("notes"); strings.Contains(notes, email) {
		t.Errorf("revenue notes still identify the tenant: %q", notes)
	}
	if got := keptRev.GetFloat("amount_idr"); got != 99000 {
		t.Errorf("revenue amount_idr = %v, want 99000 retained", got)
	}
	keptAdj, err := app.FindRecordById("revenue_adjustments", adj.Id)
	if err != nil {
		t.Fatalf("revenue adjustment must be retained: %v", err)
	}
	if got := keptAdj.GetString("tenant_id"); got != "" {
		t.Errorf("adjustment tenant_id = %q, want anonymized empty", got)
	}
	if notes := keptAdj.GetString("notes"); strings.Contains(notes, email) || strings.Contains(notes, tenantID) {
		t.Errorf("adjustment notes still identify the tenant: %q", notes)
	}
}

// assertErasureLockoutGone checks the persisted lockout row is gone.
func assertErasureLockoutGone(t *testing.T, app core.App, email string) {
	t.Helper()
	// Persisted lockout row gone.
	rows, err := app.DB().NewQuery(
		`SELECT COUNT(*) FROM rate_limit_login_lockouts WHERE key = {:key}`,
	).Bind(map[string]any{"key": loginLockoutKey(email)}).Rows()
	if err != nil {
		t.Fatalf("query lockout table: %v", err)
	}
	defer rows.Close()
	var lockoutRows int
	if rows.Next() {
		if err := rows.Scan(&lockoutRows); err != nil {
			t.Fatalf("scan lockout count: %v", err)
		}
	}
	if lockoutRows != 0 {
		t.Errorf("persisted login-lockout rows = %d, want 0", lockoutRows)
	}
}

// assertErasureInMemoryGone checks every in-memory trace (session,
// OTP code, exchange code, pairing, lockout, limiter) is dropped.
func assertErasureInMemoryGone(t *testing.T, email, token, exchangeCode string) {
	t.Helper()
	// In-memory state gone.
	if webOtpStore.getSession(hashWebToken(token)) != "" {
		t.Error("web session must be dropped")
	}
	if _, ok := webOtpStore.takeCode(email); ok {
		t.Error("pending OTP code must be dropped")
	}
	if webExchangeStore.consume(exchangeCode) != nil {
		t.Error("pending exchange code must be dropped")
	}
	if _, ok := globalPairingStore.getByCode("ERAS-0001"); ok {
		t.Error("pairing session must be dropped")
	}
	if _, ok := globalPairingStore.getByToken("test-poll-erase-token"); ok {
		t.Error("pairing poll token must be dropped")
	}
	loginLockoutTrackerInst.mu.Lock()
	_, lockoutKept := loginLockoutTrackerInst.entries[loginLockoutKey(email)]
	loginLockoutTrackerInst.mu.Unlock()
	if lockoutKept {
		t.Error("in-memory login lockout entry must be dropped")
	}
	otpRequestLimiter.mu.Lock()
	_, limiterKept := otpRequestLimiter.entries[email]
	otpRequestLimiter.mu.Unlock()
	if limiterKept {
		t.Error("email-keyed window limiter entry must be dropped")
	}
}

func TestAdminDeleteTenant_ErasureCascadeCompleteness(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	const email = "erase-me@test.com"
	fx := seedErasureCascade(t, app, email)

	var logBuf bytes.Buffer
	log.SetOutput(&logBuf)
	t.Cleanup(func() { log.SetOutput(os.Stderr) })

	rec := doJSON(mux, http.MethodDelete, "/api/v1/admin/tenants/"+fx.tenantID, lifecycleAdminKey,
		`{"confirm_email":"`+email+`","reason":"erasure request for `+email+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	assertErasureResponseCounts(t, body)
	assertErasureDeletedCollections(t, app, email, fx.tenantID, fx.sub)
	assertErasureControlTenant(t, app, fx.otherID)
	assertErasureRetainedKey(t, app, email, fx.tenantID, fx.key)
	assertErasureRetainedRevenue(t, app, email, fx.tenantID, fx.rev, fx.adj)
	assertErasureLockoutGone(t, app, email)
	assertErasureInMemoryGone(t, email, fx.token, fx.exchangeCode)

	// The delete log line carries counts only — no email, no reason text.
	if strings.Contains(logBuf.String(), email) {
		t.Errorf("delete log must not contain the tenant email:\n%s", logBuf.String())
	}
}

// A failure part-way through the extended cascade must roll back every
// earlier step, including anonymization and the in-memory drops.
func TestAdminDeleteTenant_ErasureFailureRollsBack(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "erase-fail@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)
	seedErasureRecord(t, app, identityCollection, map[string]any{
		"provider": providerGoogle, "subject": "subject-fail-1",
		"email_at_provider": "erase-fail@test.com", "tenant": tenantID,
	})
	rev := seedErasureRecord(t, app, "revenue_events", map[string]any{
		"tenant_id": tenantID, "event_id": "evt-fail-1", "provider": "midtrans",
		"amount_idr": 99000, "currency": "IDR", "tier_key": "pro",
	})

	rec := httptest.NewRecorder()
	e := requestEvent(
		&faultApp{App: app, failDelete: identityCollection},
		http.MethodDelete, tenantID, `{"confirm_email":"erase-fail@test.com"}`, rec,
	)
	_ = handleAdminDeleteTenant(e.App)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 on cascade failure, got %d: %s", rec.Code, rec.Body.String())
	}
	if _, err := app.FindRecordById("tenants", tenantID); err != nil {
		t.Errorf("tenant must survive rollback: %v", err)
	}
	if n := countWhere(t, app, identityCollection, "tenant = {:v}", map[string]any{"v": tenantID}); n != 1 {
		t.Errorf("identity rows after rollback = %d, want 1", n)
	}
	if n := countWhere(t, app, "tenant_machines", "tenant_id = {:v}", map[string]any{"v": tenantID}); n != 1 {
		t.Errorf("machines after rollback = %d, want 1", n)
	}
	keptRev, err := app.FindRecordById("revenue_events", rev.Id)
	if err != nil {
		t.Fatalf("revenue row lost on rollback: %v", err)
	}
	if got := keptRev.GetString("tenant_id"); got != tenantID {
		t.Errorf("revenue tenant_id after rollback = %q, want %q (anonymization rolled back)", got, tenantID)
	}
	if webOtpStore.getSession(hashWebToken(token)) != tenantID {
		t.Error("web session must not be dropped when the cascade rolled back")
	}
}

// Duplicate/unknown/trailing body fields must refuse before the
// cascade: {"confirm_email":"other@x","confirm_email":"<tenant>"}
// resolved last-wins and satisfied the confirm-by-email gate with a
// body whose first instruction named a different tenant, an unknown
// field was ignored, and a trailing object was never read. Erasure
// is irreversible, so the body must say exactly one thing.
func TestAdminDeleteTenant_DuplicateConfirmEmailRefusesAndKeepsTenant(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	for i, body := range []string{
		`{"confirm_email":"someone-else@test.com","confirm_email":"EMAIL"}`,
		`{"confirm_email":"EMAIL","reason":"a","reason":"b"}`,
		`{"confirm_email":"EMAIL","force":true}`,
		`{"confirm_email":"EMAIL"} {"confirm_email":"someone-else@test.com"}`,
	} {
		email := "erase-dup-" + strings.Repeat("x", i+1) + "@test.com"
		tenant := seedLifecycleTenant(t, app, email, "active")
		rec := doJSON(mux, http.MethodDelete, "/api/v1/admin/tenants/"+tenant.Id,
			lifecycleAdminKey, strings.ReplaceAll(body, "EMAIL", email))
		if rec.Code != http.StatusBadRequest {
			t.Errorf("delete body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
		if _, err := app.FindRecordById("tenants", tenant.Id); err != nil {
			t.Errorf("delete body %s: tenant erased on refused body: %v", body, err)
		}
	}
}
