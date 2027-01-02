package main

// Slice H coverage + refusal tests for activate.go, trial_emails.go,
// trial.go, enterprise_trial.go, resume.go and renew.go.

import (
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/apis"
	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// sliceHMinimalApp builds an app with only the collections not in skip
// (createMinimalCollections) plus the owned routes, so missing-collection
// refusal paths are reachable without the full boot migrations.
func sliceHMinimalApp(t *testing.T, skip map[string]bool) (*tests.TestApp, http.Handler) {
	t.Helper()
	resetRateLimiters()
	initPrivateKey(t)
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("NewTestApp: %v", err)
	}
	createMinimalCollections(t, app, skip)
	app.OnServe().BindFunc(func(se *core.ServeEvent) error {
		se.Router.POST("/api/v1/license/activate", handleActivate(app))
		se.Router.POST("/api/v1/license/renew", handleRenew(app))
		se.Router.POST("/api/v1/license/resume", handleResume(app))
		se.Router.POST(trialPath, handleTrial(app))
		se.Router.POST("/api/v1/license/enterprise-trial", handleEnterpriseTrial(app))
		se.Router.POST("/api/v1/web/subscription/resume", handleWebResumeSubscription(app))
		return se.Next()
	})
	router, err := apis.NewRouter(app)
	if err != nil {
		t.Fatalf("NewRouter: %v", err)
	}
	se := &core.ServeEvent{App: app, Router: router}
	if err := app.OnServe().Trigger(se, func(e *core.ServeEvent) error { return nil }); err != nil {
		t.Fatalf("OnServe: %v", err)
	}
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux: %v", err)
	}
	return app, mux
}

func sliceHPost(t *testing.T, mux http.Handler, path, auth, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, path, strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	if auth != "" {
		req.Header.Set("Authorization", auth)
	}
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	return rec
}

func sliceHSMTP(t *testing.T) (host, port string, captures chan smtpCapture) {
	t.Helper()
	addr, captures := runSMTPServer(t, nil, false, testTLSCertPtr(t))
	host, port, _ = net.SplitHostPort(addr)
	t.Setenv("OZ_SMTP_HOST", host)
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "")
	return host, port, captures
}

func sliceHDrain(t *testing.T, captures chan smtpCapture, want int) []smtpCapture {
	t.Helper()
	var got []smtpCapture
	deadline := time.After(5 * time.Second)
	for len(got) < want {
		select {
		case c := <-captures:
			got = append(got, c)
		case <-deadline:
			t.Fatalf("captured %d emails, want %d", len(got), want)
		}
	}
	return got
}

// ── Bug: a trial key must not renew a paid subscription ─────────────

func TestSliceH_RenewRefusesTrialKey(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehrenew0001", "slicehrenewkey1", "active")
	seedSubscription(t, app, "slicehrenew0001", "pro", "active")
	seedTrialKey(t, app, "OZ-SLICEH-TRIAL-RENEW", "enterprise", "unused", futureTestExpiryRFC3339())

	rec := servePost(t, se, "/api/v1/license/renew", "Bearer slicehrenewkey1", nil,
		`{"tenant_id":"slicehrenew0001","key":"OZ-SLICEH-TRIAL-RENEW"}`)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("trial key renew: got %d, want 403: %s", rec.Code, rec.Body.String())
	}
	key, err := app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEH-TRIAL-RENEW")
	if err != nil {
		t.Fatal(err)
	}
	if key.GetString("status") != "unused" {
		t.Errorf("trial key consumed by refused renew: status %q", key.GetString("status"))
	}
	if n := countRecords(t, app, "subscriptions"); n != 1 {
		t.Errorf("subscriptions = %d, want 1 (no renewal minted)", n)
	}
}

// ── Bug: suspended tenant must not resume ───────────────────────────

func TestSliceH_ResumeRefusesSuspendedTenant(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehresum0001", "slicehresumkey1", "suspended")
	seedSubscriptionForPause(t, app, "slicehresum0001", "plus", "paused")

	rec := servePost(t, se, "/api/v1/license/resume", "Bearer slicehresumkey1", nil, "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("suspended resume: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	sub := webResumeSub(t, app, "slicehresum0001")
	if sub.GetString("status") != "paused" {
		t.Errorf("status = %q, want still paused", sub.GetString("status"))
	}
	// Unknown api key is the same refusal shape.
	rec = servePost(t, se, "/api/v1/license/resume", "Bearer not-a-real-key-000", nil, "")
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("unknown key resume: got %d, want 401", rec.Code)
	}
}

func TestSliceH_WebResumeRefusesSuspendedTenant(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehwebres001", "slicehwebreskey", "suspended")
	seedSubscriptionForPause(t, app, "slicehwebres001", "plus", "paused")
	token := "sliceh-web-resume-token"
	webOtpStore.createSession(hashWebToken(token), "slicehwebres001")

	rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, "")
	if rec.Code != http.StatusForbidden {
		t.Fatalf("suspended web resume: got %d, want 403: %s", rec.Code, rec.Body.String())
	}
	if got := webResumeSub(t, app, "slicehwebres001").GetString("status"); got != "paused" {
		t.Errorf("status = %q, want still paused", got)
	}
}

// ── Bug: enterprise trial must not consume a code for a suspended
// tenant or a malformed email ──────────────────────────────────────

func TestSliceH_EnterpriseTrialRefusalsDoNotConsumeCode(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehent000001", "slicehentkey001", "suspended")
	// seedTenant derives slicehent000001@example.com
	seedApprovalCode(t, app, "ENT-SLICEH-SUSP1", "slicehent000001@example.com", "unused")
	seedApprovalCode(t, app, "ENT-SLICEH-BADMAIL", "x@example.com", "unused")

	rec := servePost(t, se, "/api/v1/license/enterprise-trial", "", nil,
		`{"approval_code":"ENT-SLICEH-SUSP1","email":"slicehent000001@example.com"}`)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("suspended enterprise trial: got %d, want 403: %s", rec.Code, rec.Body.String())
	}
	rec = servePost(t, se, "/api/v1/license/enterprise-trial", "", nil,
		`{"approval_code":"ENT-SLICEH-BADMAIL","email":"not-an-email"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("malformed email: got %d, want 400: %s", rec.Code, rec.Body.String())
	}
	for _, code := range []string{"ENT-SLICEH-SUSP1", "ENT-SLICEH-BADMAIL"} {
		recRow, err := app.FindFirstRecordByData("enterprise_approvals", "code", code)
		if err != nil {
			t.Fatal(err)
		}
		if recRow.GetString("status") != "unused" {
			t.Errorf("code %s consumed by a refused redemption: %q", code, recRow.GetString("status"))
		}
	}
	if n := countRecords(t, app, "license_keys"); n != 0 {
		t.Errorf("license_keys = %d, want 0", n)
	}
	// Whitespace/lowercase code is canonicalised before the length check.
	seedApprovalCode(t, app, "ENT-SLICEH-OK001", "ok@example.com", "unused")
	rec = servePost(t, se, "/api/v1/license/enterprise-trial", "", nil,
		`{"approval_code":"  ent-sliceh-ok001  ","email":"ok@example.com"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("canonicalised code: got %d, want 200: %s", rec.Code, rec.Body.String())
	}
}

// ── Bug: trial claim validation (platform / version / email) ────────

func TestSliceH_TrialClaimRejectsBadMetadata(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	cases := []string{
		`{"hardware_fingerprint":"` + trialFP1 + `","platform":"plan9","app_version":"1.0"}`,
		`{"hardware_fingerprint":"` + trialFP1 + `","platform":"linux","app_version":"` + strings.Repeat("v", 33) + `"}`,
		`{"hardware_fingerprint":"` + trialFP1 + `","platform":"linux","app_version":"1.0","email":"nope"}`,
		`{"hardware_fingerprint":`,
	}
	for _, body := range cases {
		rec := servePost(t, se, trialPath, "", nil, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("body %s: got %d, want 400: %s", body, rec.Code, rec.Body.String())
		}
	}
	if n := countRecords(t, app, "trial_registrations"); n != 0 {
		t.Errorf("trial_registrations = %d, want 0 after refusals", n)
	}
	// Empty platform/version default to unknown and still claim.
	rec := servePost(t, se, trialPath, "", nil,
		`{"hardware_fingerprint":"`+trialFP1+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("defaults claim: got %d: %s", rec.Code, rec.Body.String())
	}
	reg, err := app.FindFirstRecordByData("trial_registrations", "hardware_fingerprint", trialFP1)
	if err != nil {
		t.Fatal(err)
	}
	if reg.GetString("platform") != "unknown" || reg.GetString("app_version") != "unknown" {
		t.Errorf("defaults not stored: %q %q", reg.GetString("platform"), reg.GetString("app_version"))
	}
}

func TestSliceH_NormalizeHardwareFingerprintForms(t *testing.T) {
	hw := "hw_" + strings.Repeat("ab12", 16)
	cases := map[string]string{
		hw:                               hw,
		"  " + strings.ToUpper(hw) + " ": hw,
		"A1B2C3D4E5F6078":                "a1b2c3d4e5f6078",
		"hw_" + strings.Repeat("g", 64):  "",
		"hw_" + strings.Repeat("a", 63):  "",
		"hw_" + strings.Repeat("a", 65):  "",
		"a1b2c3d4e5f607g":                "",
		"":                               "",
		"a1b2c3d4e5f607":                 "",
	}
	for in, want := range cases {
		if got := normalizeHardwareFingerprint(in); got != want {
			t.Errorf("normalizeHardwareFingerprint(%q) = %q, want %q", in, got, want)
		}
	}
}

// ── Bug: recordTrialClaim audit trail must survive quoted keys ──────

func TestSliceH_RecordTrialClaimQuotedKey(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehclaim0001", "slicehclaimkey1", "active")

	if n, _ := recordTrialClaim(app, "", trialFP1, "", ""); n != 0 {
		t.Errorf("empty email count = %d, want 0", n)
	}
	if n, _ := recordTrialClaim(app, "q@example.com", "", "", ""); n != 0 {
		t.Errorf("empty device count = %d, want 0", n)
	}
	n, first := recordTrialClaim(app, "Q@Example.com", trialFP1, "", `OZ-"quoted"\key`)
	if n != 1 || first == "" {
		t.Fatalf("first claim = (%d,%q)", n, first)
	}
	// Repeat fills the tenant and appends without corrupting the JSON.
	n, _ = recordTrialClaim(app, "q@example.com", trialFP1, "slicehclaim0001", "OZ-SECOND")
	if n != 2 {
		t.Fatalf("repeat count = %d, want 2", n)
	}
	row, err := app.FindFirstRecordByData("trial_claims", "claim_hash", trialClaimHash("q@example.com", trialFP1))
	if err != nil {
		t.Fatal(err)
	}
	var keys []string
	if err := json.Unmarshal([]byte(row.GetString("trial_keys")), &keys); err != nil {
		t.Fatalf("trial_keys is not valid JSON %q: %v", row.GetString("trial_keys"), err)
	}
	if len(keys) != 2 || keys[0] != `OZ-"quoted"\key` || keys[1] != "OZ-SECOND" {
		t.Errorf("keys = %q", keys)
	}
	if got := row.GetStringSlice("tenant_id"); len(got) != 1 || got[0] != "slicehclaim0001" {
		t.Errorf("tenant_id = %v", got)
	}
}

// ── Bug: day-14 trial email carried fmt %!(EXTRA ...) garbage, and
// the scanner only matched a subscriptions.is_trial column production
// does not have (the signed payload is the trial marker). ───────────

func TestSliceH_TrialScannerDay14CleanAndPayloadMarked(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	tenant := seedTrialTenant(t, app, "day14@example.com", "+14155551234")
	now := time.Now().UTC()
	sub := seedTrialSubscription(t, app, tenant.Id, "pro", now.Add(-15*24*time.Hour), now.Add(-24*time.Hour))
	// Production shape: no is_trial flag on the row, trial state lives
	// in the signed payload minted at activation.
	sub.Set("is_trial", false)
	sub.Set("signed_payload", `{"tenant_id":"`+tenant.Id+`","tier_key":"pro","is_trial":true,"trial_ends_at":"`+now.Format(time.RFC3339)+`"}`)
	if err := app.Save(sub); err != nil {
		t.Fatal(err)
	}

	runTrialEmailScanner(app)
	got := sliceHDrain(t, captures, 2) // day-7 catch-up + day-14
	for _, c := range got {
		body := string(c.data)
		if strings.Contains(body, "%!") || strings.Contains(body, "EXTRA") {
			t.Errorf("format garbage in trial email:\n%s", body)
		}
	}
	joined := string(got[0].data) + string(got[1].data)
	if !strings.Contains(joined, "trial ends tomorrow") {
		t.Errorf("day-14 email missing:\n%s", joined)
	}
	// Idempotent second scan.
	runTrialEmailScanner(app)
	select {
	case extra := <-captures:
		t.Errorf("duplicate email on rescan: %v", extra.rcpt)
	case <-time.After(300 * time.Millisecond):
	}
}

// ── Bug: win-back emails rendered a literal %% ──────────────────────

func sliceHSeedExpiredSub(t *testing.T, app *tests.TestApp, tenantID, status string, expiresAt time.Time) *core.Record {
	t.Helper()
	col, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatal(err)
	}
	rec := core.NewRecord(col)
	rec.Set("tenant_id", tenantID)
	rec.Set("tier_key", "plus")
	rec.Set("status", status)
	rec.Set("starts_at", expiresAt.AddDate(-1, 0, 0))
	rec.Set("expires_at", expiresAt)
	rec.Set("grace_until", expiresAt.AddDate(0, 0, 14))
	rec.Set("signed_payload", "{}")
	rec.Set("signature", "sig")
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed expired sub: %v", err)
	}
	return rec
}

func TestSliceH_WinBackScannerSinglePercentAndIdempotent(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	tenant := seedTrialTenant(t, app, "winback@example.com", "+14155551234")
	sliceHSeedExpiredSub(t, app, tenant.Id, "expired", time.Now().UTC().Add(-8*24*time.Hour))

	runWinBackScanner(app)
	got := sliceHDrain(t, captures, 1)
	body := string(got[0].data)
	if !strings.Contains(body, "20% off") || strings.Contains(body, "20%%") {
		t.Errorf("win-back percent rendering wrong:\n%s", body)
	}
	runWinBackScanner(app)
	select {
	case extra := <-captures:
		t.Errorf("duplicate win-back: %v", extra.rcpt)
	case <-time.After(300 * time.Millisecond):
	}
}

func TestSliceH_WinBackScannerBranches(t *testing.T) {
	// No SMTP configured: silent no-op.
	t.Setenv("OZ_SMTP_HOST", "")
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	runWinBackScanner(app)
	runTrialEmailScanner(app)

	// Missing subscriptions collection: query error, no panic.
	empty, err := tests.NewTestApp()
	if err != nil {
		t.Fatal(err)
	}
	defer empty.Cleanup()
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	runWinBackScanner(empty)
	runTrialEmailScanner(empty)
	runAutoResumeScanner(empty)

	// Log helpers against a missing collection.
	if err := logTrialEmailSent(empty, "sub123", 7); err == nil {
		t.Error("logTrialEmailSent without collection must error")
	}
	if err := logWinBackEmailSent(empty, "sub123", "winback_7d"); err == nil {
		t.Error("logWinBackEmailSent without collection must error")
	}
	// And the success path for the win-back log.
	if err := logWinBackEmailSent(app, "sub-winback-h", "winback_30d"); err != nil {
		t.Fatalf("logWinBackEmailSent: %v", err)
	}
	if !winBackAlreadySent(app, "sub-winback-h", "winback_30d") {
		t.Error("win-back log row not visible to the idempotency check")
	}
	if err := logTrialEmailSent(app, "sub-trial-h", 14); err != nil {
		t.Fatalf("logTrialEmailSent: %v", err)
	}
}

func TestSliceH_TrialScannerSkipsAndFailures(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	now := time.Now().UTC()

	// Not yet at day 7: nothing sent.
	young := seedTrialTenant(t, app, "young@example.com", "+628123456789")
	seedTrialSubscription(t, app, young.Id, "plus", now.Add(-3*24*time.Hour), now.Add(11*24*time.Hour))
	// Tenant row deleted after seeding: skipped, not fatal.
	ghost := seedTrialTenant(t, app, "ghost@example.com", "+628123456780")
	seedTrialSubscription(t, app, ghost.Id, "plus", now.Add(-9*24*time.Hour), now.Add(5*24*time.Hour))
	if err := app.Delete(ghost); err != nil {
		t.Fatal(err)
	}
	// Pro segment, Indonesian locale.
	pro := seedTrialTenant(t, app, "proid@example.com", "628123456781")
	seedTrialSubscription(t, app, pro.Id, "pro", now.Add(-9*24*time.Hour), now.Add(5*24*time.Hour))

	runTrialEmailScanner(app)
	got := sliceHDrain(t, captures, 1)
	if len(got[0].rcpt) != 1 || got[0].rcpt[0] != "proid@example.com" {
		t.Errorf("rcpt = %v, want proid only", got[0].rcpt)
	}
	if !strings.Contains(string(got[0].data), "Tampilan dapur") {
		t.Errorf("expected Indonesian pro subject:\n%s", got[0].data)
	}
}

func TestSliceH_TrialScannerSendAndLogFailures(t *testing.T) {
	// SMTP host set but nothing listening: send fails, no log row, and a
	// later scan can retry (failure must not mark the milestone sent).
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "1")
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	now := time.Now().UTC()
	tenant := seedTrialTenant(t, app, "sendfail@example.com", "+14155551234")
	sub := seedTrialSubscription(t, app, tenant.Id, "plus", now.Add(-9*24*time.Hour), now.Add(5*24*time.Hour))
	runTrialEmailScanner(app)
	if emailAlreadySent(app, sub.Id, 7) {
		t.Error("failed send must not be logged as sent")
	}

	// Log write failure after a successful send: email still goes out.
	_, _, captures := sliceHSMTP(t)
	app.OnRecordCreateExecute("trial_email_log").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced log failure")
	})
	runTrialEmailScanner(app)
	got := sliceHDrain(t, captures, 1)
	if got[0].rcpt[0] != "sendfail@example.com" {
		t.Errorf("rcpt = %v", got[0].rcpt)
	}
}

func TestSliceH_WinBackScannerSkipsAndFailures(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	now := time.Now().UTC()

	// Not yet 7 days past expiry.
	early := seedTrialTenant(t, app, "early@example.com", "+14155551234")
	sliceHSeedExpiredSub(t, app, early.Id, "expired", now.Add(-3*24*time.Hour))
	// Grace-period sub past grace_until, 31 days out: both milestones,
	// Indonesian locale.
	late := seedTrialTenant(t, app, "late@example.com", "+628123456782")
	sub := sliceHSeedExpiredSub(t, app, late.Id, "grace_period", now.Add(-31*24*time.Hour))
	sub.Set("grace_until", now.Add(-17*24*time.Hour))
	if err := app.Save(sub); err != nil {
		t.Fatal(err)
	}
	// Tenant deleted: skipped.
	ghost := seedTrialTenant(t, app, "wbghost@example.com", "+14155551235")
	sliceHSeedExpiredSub(t, app, ghost.Id, "expired", now.Add(-40*24*time.Hour))
	if err := app.Delete(ghost); err != nil {
		t.Fatal(err)
	}

	runWinBackScanner(app)
	got := sliceHDrain(t, captures, 2)
	joined := string(got[0].data) + string(got[1].data)
	if strings.Contains(joined, "%%") {
		t.Errorf("double percent in win-back:\n%s", joined)
	}
	if !strings.Contains(joined, "diskon 20%") || !strings.Contains(joined, "diskon 30%") {
		t.Errorf("expected both Indonesian win-back offers:\n%s", joined)
	}
}

func TestSliceH_SendTrialEmailDefaultFrom(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	if err := sendTrialEmail("to@example.com", "Subj", "Body"); err != nil {
		t.Fatalf("sendTrialEmail: %v", err)
	}
	got := sliceHDrain(t, captures, 1)
	if !strings.Contains(string(got[0].data), "From: kasir.mu <no-reply@kasir.mu>") {
		t.Errorf("default From missing:\n%s", got[0].data)
	}
}

func TestSliceH_NextTrialEmailScanBoundaries(t *testing.T) {
	cases := []struct{ now, want string }{
		{"2026-01-01T00:00:00Z", "2026-01-01T08:00:00Z"},
		{"2026-01-01T07:59:59Z", "2026-01-01T08:00:00Z"},
		{"2026-01-01T08:00:00Z", "2026-01-02T08:00:00Z"},
		{"2026-01-31T23:00:00Z", "2026-02-01T08:00:00Z"},
	}
	for _, tc := range cases {
		now, _ := time.Parse(time.RFC3339, tc.now)
		if got := nextTrialEmailScan(now).Format(time.RFC3339); got != tc.want {
			t.Errorf("nextTrialEmailScan(%s) = %s, want %s", tc.now, got, tc.want)
		}
	}
}

// ── activate.go: rotation notice SMTP ───────────────────────────────

func TestSliceH_RotationNoticeSMTP(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "  ")
	if err := sendAPIKeyRotationNoticeSMTP("owner@example.com"); err == nil ||
		!strings.Contains(err.Error(), "OZ_SMTP_HOST") {
		t.Errorf("missing host: err = %v", err)
	}
	// Header injection in the recipient is refused before dialing.
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	if err := sendAPIKeyRotationNoticeSMTP("owner@example.com\r\nBcc: evil@example.com"); err == nil ||
		!strings.Contains(err.Error(), "invalid recipient") {
		t.Errorf("CRLF recipient: err = %v", err)
	}
	_, _, captures := sliceHSMTP(t)
	t.Setenv("OZ_SMTP_FROM", "alerts@kasir.mu")
	if err := sendAPIKeyRotationNoticeSMTP("owner@example.com"); err != nil {
		t.Fatalf("send notice: %v", err)
	}
	got := sliceHDrain(t, captures, 1)
	body := string(got[0].data)
	for _, want := range []string{"From: kasir.mu <alerts@kasir.mu>", "To: owner@example.com",
		"Subject: Your kasir.mu license key was re-activated", "rotated your license management key"} {
		if !strings.Contains(body, want) {
			t.Errorf("notice missing %q:\n%s", want, body)
		}
	}
	// Default From when unset.
	t.Setenv("OZ_SMTP_FROM", "")
	if err := sendAPIKeyRotationNoticeSMTP("owner@example.com"); err != nil {
		t.Fatal(err)
	}
	got = sliceHDrain(t, captures, 1)
	if !strings.Contains(string(got[0].data), "<no-reply@kasir.mu>") {
		t.Errorf("default From missing:\n%s", got[0].data)
	}
}

// ── activate.go: trial lock / machine helpers ───────────────────────

func TestSliceH_EnforceTrialLockBranches(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehlock00001", "slicehlockkey01", "active")

	// Legacy non-fingerprint values skip the lock.
	if err := enforceTrialLock(app, "legacy-machine", "also-legacy", "slicehlock00001", 14); err != nil {
		t.Errorf("legacy skip: %v", err)
	}
	// First claim registers; same tenant re-claim allowed.
	if err := enforceTrialLock(app, "", trialFP1, "slicehlock00001", 14); err != nil {
		t.Fatalf("first claim: %v", err)
	}
	if err := enforceTrialLock(app, trialFP1, "", "slicehlock00001", 14); err != nil {
		t.Errorf("same tenant: %v", err)
	}
	// Different tenant: typed denial with a readable Error().
	err := enforceTrialLock(app, trialFP1, "", "othertenant0001", 14)
	denied, ok := err.(*trialLockDenied)
	if !ok {
		t.Fatalf("different tenant err = %T %v, want *trialLockDenied", err, err)
	}
	if denied.code != "TRIAL_ALREADY_CLAIMED" || denied.Error() == "" || denied.expiredAt == "" {
		t.Errorf("denied = %+v", denied)
	}
	// Ownerless legacy registration allows the claim.
	seedTrialRegistration(t, app, trialFP2, "")
	if err := enforceTrialLock(app, trialFP2, "", "othertenant0001", 14); err != nil {
		t.Errorf("ownerless legacy: %v", err)
	}
	// Erasure-retained fraud hash refuses even with no registration row.
	salt := trialFraudSalt(app)
	if salt == "" {
		t.Fatal("fraud salt not provisioned in test app")
	}
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatal(err)
	}
	row := core.NewRecord(coll)
	row.Set("hash", trialFraudHash(salt, "device", "0123456789abcde"))
	row.Set("kind", "device")
	row.Set("retained_at", time.Now().UTC())
	if err := app.Save(row); err != nil {
		t.Fatal(err)
	}
	if err := enforceTrialLock(app, "0123456789abcde", "", "slicehlock00001", 14); err == nil {
		t.Error("fraud-retained device must be refused")
	}
}

func TestSliceH_EnforceTrialLockMissingCollectionAndSaveFailure(t *testing.T) {
	app, _ := sliceHMinimalApp(t, map[string]bool{"tenant_machines": true})
	defer app.Cleanup()
	err := enforceTrialLock(app, trialFP1, "", "tenant000000001", 14)
	if err == nil || !strings.Contains(err.Error(), "trial_registrations") {
		t.Errorf("missing collection err = %v", err)
	}
	if _, err := machineLimitExceeded(app, "tenant000000001", trialFP1, "enterprise", 0); err != nil {
		t.Errorf("unlimited tier must not query: %v", err)
	}
	if conflict, err := registerMachine(app, trialFP1, "tenant000000001", true); conflict || err != nil {
		t.Errorf("registerMachine without collection = (%v,%v), want non-fatal", conflict, err)
	}

	resetRateLimiters()
	full, _ := setupDirectApp(t)
	defer full.Cleanup()
	seedTenant(t, full, "slicehlock00002", "slicehlockkey02", "active")
	full.OnRecordCreateExecute("trial_registrations").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced registration failure")
	})
	// Save failure degrades (trial still mints), never bricks activation.
	if err := enforceTrialLock(full, trialFP1, "", "slicehlock00002", 14); err != nil {
		t.Errorf("save-failure degrade: %v", err)
	}
	full.OnRecordCreateExecute("tenant_machines").BindFunc(func(e *core.RecordEvent) error {
		if e.Record.Id == "slicehmachine01" {
			return errors.New("forced machine failure")
		}
		return e.Next()
	})
	if conflict, err := registerMachine(full, "slicehmachine01", "slicehlock00002", true); conflict || err == nil {
		t.Errorf("registerMachine save failure = (%v,%v), want error", conflict, err)
	}
	// Conflict: machine owned by another tenant.
	seedTenant(t, full, "slicehlock00003", "slicehlockkey03", "active")
	machColl, _ := full.FindCollectionByNameOrId("tenant_machines")
	mach := core.NewRecord(machColl)
	mach.Set("id", "slicehmachine02")
	mach.Set("tenant_id", "slicehlock00003")
	if err := full.Save(mach); err != nil {
		t.Fatal(err)
	}
	if conflict, err := registerMachine(full, "slicehmachine02", "slicehlock00002", true); !conflict || err != nil {
		t.Errorf("registerMachine conflict = (%v,%v)", conflict, err)
	}
}

// ── activate.go: handler refusal / failure branches ─────────────────

func TestSliceH_ActivateRefusalBranches(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	// Empty Bearer credential.
	rec := servePost(t, se, "/api/v1/license/activate", "Bearer ", nil,
		`{"key":"OZ-X","email":"a@example.com","machine_id":"m1"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("empty bearer: got %d, want 401", rec.Code)
	}
	// Suspended existing tenant.
	seedTenant(t, app, "slicehact000001", "slicehactkey001", "suspended")
	seedLicenseKey(t, app, "OZ-SLICEH-SUSP", "pro", "unused", futureTestExpiryRFC3339())
	rec = servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-SUSP","email":"slicehact000001@example.com","machine_id":"slicehmach00001"}`)
	if rec.Code != http.StatusForbidden {
		t.Errorf("suspended tenant: got %d, want 403: %s", rec.Code, rec.Body.String())
	}
	// Existing tenant + key in an unexpected (expired) status.
	seedTenant(t, app, "slicehact000002", "slicehactkey002", "active")
	seedLicenseKey(t, app, "OZ-SLICEH-EXPSTATUS", "pro", "expired", futureTestExpiryRFC3339())
	rec = servePost(t, se, "/api/v1/license/activate", "Bearer slicehactkey002", nil,
		`{"key":"OZ-SLICEH-EXPSTATUS","email":"slicehact000002@example.com","machine_id":"slicehmach00002"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("expired-status key: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	// Machine already registered to a different tenant -> 409.
	seedLicenseKey(t, app, "OZ-SLICEH-CONFLICT", "pro", "unused", futureTestExpiryRFC3339())
	machColl, _ := app.FindCollectionByNameOrId("tenant_machines")
	mach := core.NewRecord(machColl)
	mach.Set("id", "slicehmachine03")
	mach.Set("tenant_id", "slicehact000002")
	if err := app.Save(mach); err != nil {
		t.Fatal(err)
	}
	rec = servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-CONFLICT","email":"brandnew@example.com","machine_id":"slicehmachine03"}`)
	if rec.Code != http.StatusConflict {
		t.Errorf("machine conflict: got %d, want 409: %s", rec.Code, rec.Body.String())
	}
}

func TestSliceH_ActivateInvalidAllowedTypesStillMints(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedLicenseKeyWithLimits(t, app, "OZ-SLICEH-BADTYPES", "pro", "unused",
		futureTestExpiryRFC3339(), 5, 3, "not-json{")
	rec := servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-BADTYPES","email":"badtypes@example.com","machine_id":"slicehmach00010"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("invalid allowed_types: got %d: %s", rec.Code, rec.Body.String())
	}
	payload := signedPayloadFrom(t, rec.Body.Bytes())
	if len(payload.AllowedTypes) != 0 {
		t.Errorf("allowed_types = %v, want empty on malformed stored JSON", payload.AllowedTypes)
	}
}

func TestSliceH_ActivateSaveFailures(t *testing.T) {
	// Tenant create failure -> 500, key untouched.
	resetRateLimiters()
	app, se := setupDirectApp(t)
	seedLicenseKey(t, app, "OZ-SLICEH-TENFAIL", "pro", "unused", futureTestExpiryRFC3339())
	app.OnRecordCreateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced tenant failure")
	})
	rec := servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-TENFAIL","email":"tenfail@example.com","machine_id":"slicehmach00020"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("tenant save failure: got %d, want 500", rec.Code)
	}
	app.Cleanup()

	// Subscription create failure -> 500.
	resetRateLimiters()
	app, se = setupDirectApp(t)
	defer app.Cleanup()
	seedLicenseKey(t, app, "OZ-SLICEH-SUBFAIL", "pro", "unused", futureTestExpiryRFC3339())
	app.OnRecordCreateExecute("subscriptions").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced subscription failure")
	})
	rec = servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-SUBFAIL","email":"subfail@example.com","machine_id":"slicehmach00021"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("subscription save failure: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
}

// Key-consumption save failure fails closed (landed behaviour,
// activate_key_save_failclosed_test.go): granting a subscription
// while the key stays "unused" would leave it replayable for a
// second term, so activation must 500, grant no payload, and roll
// the subscription back, leaving the key unused for one retry.
func TestSliceH_ActivateKeyMarkFailureFailsClosed(t *testing.T) {
	// Fail-closed contract (activate_key_save_failclosed_test.go): granting
	// the payload while the key row stays "unused" leaves the purchased key
	// replayable for a second term, so a key-mark failure must refuse the
	// activation and roll the subscription back with it.
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedLicenseKey(t, app, "OZ-SLICEH-KEYFAIL", "pro", "unused", futureTestExpiryRFC3339())
	app.OnRecordUpdateExecute("license_keys").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced key update failure")
	})
	rec := servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-KEYFAIL","email":"keyfail@example.com","machine_id":"slicehmach00030"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("key-mark failure must fail closed: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Errorf("key-mark failure granted a signed subscription: %s", rec.Body.String())
	}
	if n := countRecords(t, app, "subscriptions"); n != 0 {
		t.Errorf("subscriptions = %d, want 0 (rolled back)", n)
	}
	key, err := app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEH-KEYFAIL")
	if err != nil {
		t.Fatal(err)
	}
	if key.GetString("status") != "unused" {
		t.Errorf("key status = %q, want unused for one healthy retry", key.GetString("status"))
	}
}

func TestSliceH_ReactivationBranches(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehreact0001", "slicehreactkey1", "active")
	// Activated key but NO active subscription -> 500.
	seedActivatedLicenseKey(t, app, "OZ-SLICEH-REACT1", "pro", "activated",
		futureTestExpiryRFC3339(), "slicehreact0001")
	rec := servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-REACT1","email":"slicehreact0001@example.com","machine_id":"slicehmach00040"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("reactivation without sub: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	// With a sub, a wrong recovery code -> 401 and no rotation.
	seedSubscription(t, app, "slicehreact0001", "pro", "active")
	rec = servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-REACT1","email":"slicehreact0001@example.com","machine_id":"slicehmach00040","recovery_code":"000000"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("wrong recovery code: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	// Valid code but the owner notice fails: rotation still succeeds.
	origNotice := sendAPIKeyRotationNotice
	sendAPIKeyRotationNotice = func(to string) error { return errors.New("smtp down") }
	defer func() { sendAPIKeyRotationNotice = origNotice }()
	webOtpStore.storeCode("slicehreact0001@example.com", hashOtpCode("123456"))
	rec = servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-REACT1","email":"slicehreact0001@example.com","machine_id":"slicehmach00040","recovery_code":"123456"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("rotation with failing notice: got %d: %s", rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatal(err)
	}
	if resp["api_key"] == nil || resp["api_key"] == "" {
		t.Errorf("rotated api_key missing: %v", resp)
	}
	// Tenant save failure during rotation -> 500.
	resetRateLimiters()
	app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced tenant update failure")
	})
	webOtpStore.storeCode("slicehreact0001@example.com", hashOtpCode("654321"))
	rec = servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-REACT1","email":"slicehreact0001@example.com","machine_id":"slicehmach00040","recovery_code":"654321"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("rotation save failure: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
}

func TestSliceH_WebhookKeyExistingTenantSaveFailure(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehhook00001", "slicehhookkey01", "active")
	seedLicenseKey(t, app, "OZ-SLICEH-HOOK1", "pro", "unused", futureTestExpiryRFC3339())
	key, err := app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEH-HOOK1")
	if err != nil {
		t.Fatal(err)
	}
	key.Set("paddle_sub_id", "sub_sliceh_1")
	if err := app.Save(key); err != nil {
		t.Fatal(err)
	}
	app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced tenant update failure")
	})
	rec := servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-HOOK1","email":"slicehhook00001@example.com","machine_id":"slicehmach00050"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("webhook-key mint save failure: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
}

// Webhook-reuse twin of the key-mark fail-closed rule above: a
// failed key-consumption save must 500 with no minted credential,
// keep the original subscription, and leave the key unused.
func TestSliceH_PaddleReuseKeyMarkFailureFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehpaddle001", "slicehpaddlekey", "active")
	seedSubscription(t, app, "slicehpaddle001", "pro", "active")
	seedLicenseKey(t, app, "OZ-SLICEH-PADDLE1", "pro", "unused", futureTestExpiryRFC3339())
	key, _ := app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEH-PADDLE1")
	key.Set("paddle_sub_id", "sub_sliceh_2")
	if err := app.Save(key); err != nil {
		t.Fatal(err)
	}
	app.OnRecordUpdateExecute("license_keys").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced key update failure")
	})
	rec := servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-SLICEH-PADDLE1","email":"slicehpaddle001@example.com","machine_id":"slicehmach00060"}`)
	// Same fail-closed contract on the webhook-reuse branch: no payload and
	// no minted api_key while the key row stays "unused" and replayable.
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("paddle reuse key-mark failure must fail closed: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") || strings.Contains(rec.Body.String(), "api_key") {
		t.Errorf("paddle reuse key-mark failure granted a credential: %s", rec.Body.String())
	}
	if n := countRecords(t, app, "subscriptions"); n != 1 {
		t.Errorf("subscriptions = %d, want 1 (original, no duplicate mint)", n)
	}
	key, err := app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEH-PADDLE1")
	if err != nil {
		t.Fatal(err)
	}
	if key.GetString("status") != "unused" {
		t.Errorf("key status = %q, want unused for one healthy retry", key.GetString("status"))
	}
}

// ── renew.go branches ───────────────────────────────────────────────

func TestSliceH_RenewRateAndKeyBlock(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehrnw000001", "slicehrnwkey001", "active")
	seedSubscription(t, app, "slicehrnw000001", "pro", "active")
	seedLicenseKey(t, app, "OZ-SLICEH-RNW1", "pro", "unused", futureTestExpiryRFC3339())

	// Per-key brute-force cooldown.
	for i := 0; i < 10; i++ {
		keyFailTracker.recordFailure("OZ-SLICEH-RNW1")
	}
	rec := servePost(t, se, "/api/v1/license/renew", "Bearer slicehrnwkey001", nil,
		`{"tenant_id":"slicehrnw000001","key":"OZ-SLICEH-RNW1"}`)
	if rec.Code != http.StatusTooManyRequests {
		t.Errorf("blocked key renew: got %d, want 429: %s", rec.Code, rec.Body.String())
	}

	// Per-IP budget exhausted.
	resetRateLimiters()
	for i := 0; i < ipRateLimiter.maxPerHr; i++ {
		ipRateLimiter.allow("192.0.2.1")
	}
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatal(err)
	}
	req := httptest.NewRequest(http.MethodPost, "/api/v1/license/renew",
		strings.NewReader(`{"tenant_id":"slicehrnw000001","key":"OZ-SLICEH-RNW1"}`))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer slicehrnwkey001")
	req.RemoteAddr = "192.0.2.1:1234"
	rr := httptest.NewRecorder()
	mux.ServeHTTP(rr, req)
	if rr.Code != http.StatusTooManyRequests {
		t.Errorf("rate-limited renew: got %d, want 429: %s", rr.Code, rr.Body.String())
	}
}

func TestSliceH_RenewTierDurationsAndExpiredBase(t *testing.T) {
	cases := []struct {
		tier  string
		years int
	}{
		{"free", 100},
		{"enterprise", 3},
		{"premium", 1},
	}
	for _, tc := range cases {
		t.Run(tc.tier, func(t *testing.T) {
			resetRateLimiters()
			app, se := setupDirectApp(t)
			defer app.Cleanup()
			tenantID := fmt.Sprintf("slicehrnw%s", tc.tier)
			tenantID = (tenantID + "000000000000000")[:15]
			seedTenant(t, app, tenantID, "slicehrnwkey-"+tc.tier, "active")
			// Current sub already expired: renewal bases from now.
			seedSubscriptionStatus(t, app, tenantID, "pro", "active", time.Now().UTC().AddDate(-2, 0, 0))
			// seedSubscriptionStatus sets expires +1y from starts; force past.
			sub, err := app.FindFirstRecordByFilter("subscriptions", "tenant_id = {:tid}",
				map[string]any{"tid": tenantID})
			if err != nil {
				t.Fatal(err)
			}
			sub.Set("expires_at", time.Now().UTC().AddDate(0, 0, -10))
			if err := app.Save(sub); err != nil {
				t.Fatal(err)
			}
			key := "OZ-SLICEH-RNW-" + strings.ToUpper(tc.tier)
			seedLicenseKeyWithLimits(t, app, key, tc.tier, "unused",
				futureTestExpiryRFC3339(), 5, 3, "not-json{")
			rec := servePost(t, se, "/api/v1/license/renew", "Bearer slicehrnwkey-"+tc.tier, nil,
				fmt.Sprintf(`{"tenant_id":%q,"key":%q}`, tenantID, key))
			if rec.Code != http.StatusOK {
				t.Fatalf("renew %s: got %d: %s", tc.tier, rec.Code, rec.Body.String())
			}
			payload := signedPayloadFrom(t, rec.Body.Bytes())
			expires, err := time.Parse(time.RFC3339, payload.ExpiresAt)
			if err != nil {
				t.Fatal(err)
			}
			want := time.Now().UTC().AddDate(tc.years, 0, 0)
			if diff := expires.Sub(want); diff < -48*time.Hour || diff > 48*time.Hour {
				t.Errorf("%s expiry = %v, want ~%v", tc.tier, expires, want)
			}
			if len(payload.AllowedTypes) != 0 {
				t.Errorf("malformed allowed_types must mint empty, got %v", payload.AllowedTypes)
			}
		})
	}
}

func TestSliceH_RenewSaveFailures(t *testing.T) {
	// New subscription save failure -> 500, key not consumed.
	resetRateLimiters()
	app, se := setupDirectApp(t)
	seedTenant(t, app, "slicehrnwfail01", "slicehrnwfailk1", "active")
	seedSubscription(t, app, "slicehrnwfail01", "pro", "active")
	seedLicenseKey(t, app, "OZ-SLICEH-RNWFAIL", "pro", "unused", futureTestExpiryRFC3339())
	app.OnRecordCreateExecute("subscriptions").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced subscription failure")
	})
	rec := servePost(t, se, "/api/v1/license/renew", "Bearer slicehrnwfailk1", nil,
		`{"tenant_id":"slicehrnwfail01","key":"OZ-SLICEH-RNWFAIL"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("renew sub save failure: got %d, want 500", rec.Code)
	}
	key, _ := app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEH-RNWFAIL")
	if key.GetString("status") != "unused" {
		t.Errorf("key consumed on failed renew: %q", key.GetString("status"))
	}
	app.Cleanup()

	// Old-sub expire + key-mark failures fail closed: the renewal
	// writes are atomic, so a failed key consumption must not grant
	// the extension while leaving the key replayable.
	resetRateLimiters()
	app, se = setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehrnwfail02", "slicehrnwfailk2", "active")
	seedSubscription(t, app, "slicehrnwfail02", "pro", "active")
	seedLicenseKey(t, app, "OZ-SLICEH-RNWWARN", "pro", "unused", futureTestExpiryRFC3339())
	app.OnRecordUpdateExecute("subscriptions").BindFunc(func(e *core.RecordEvent) error {
		if e.Record.GetString("status") == "expired" {
			return errors.New("forced expire failure")
		}
		return e.Next()
	})
	app.OnRecordUpdateExecute("license_keys").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced key failure")
	})
	rec = servePost(t, se, "/api/v1/license/renew", "Bearer slicehrnwfailk2", nil,
		`{"tenant_id":"slicehrnwfail02","key":"OZ-SLICEH-RNWWARN"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("renew expire/key save failures: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	key, _ = app.FindFirstRecordByData("license_keys", "key", "OZ-SLICEH-RNWWARN")
	if key.GetString("status") != "unused" {
		t.Errorf("key consumed on rolled-back renew: %q", key.GetString("status"))
	}
	subs, _ := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": "slicehrnwfail02"})
	if len(subs) != 1 || subs[0].GetString("status") != "active" {
		t.Errorf("rolled-back renew left %d subs, want original 1 active", len(subs))
	}
}

// ── resume.go branches ──────────────────────────────────────────────

func TestSliceH_ResumeSubscriptionCoreBranches(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehcore00001", "slicehcorekey01", "active")
	seedSubscriptionForPause(t, app, "slicehcore00001", "plus", "paused")
	sub := webResumeSub(t, app, "slicehcore00001")
	now := time.Now().UTC()
	// Future paused_at + malformed allowed_types: zero extension, empty types.
	sub.Set("paused_at", now.Add(24*time.Hour))
	sub.Set("paused_until", now.Add(48*time.Hour))
	sub.Set("allowed_types", "not-json{")
	if err := app.Save(sub); err != nil {
		t.Fatal(err)
	}
	origExpiry := sub.GetDateTime("expires_at").Time()
	payload, sig, newExpiry, ext, err := resumeSubscription(app, sub, now)
	if err != nil {
		t.Fatalf("resumeSubscription: %v", err)
	}
	if ext != 0 || !newExpiry.Equal(origExpiry) {
		t.Errorf("future pause extension = %v expiry %v, want 0 / %v", ext, newExpiry, origExpiry)
	}
	if payload == "" || sig == "" {
		t.Error("payload/signature must be minted")
	}
	var decoded SubscriptionPayload
	if err := json.Unmarshal([]byte(payload), &decoded); err != nil {
		t.Fatal(err)
	}
	if len(decoded.AllowedTypes) != 0 {
		t.Errorf("allowed_types = %v, want empty", decoded.AllowedTypes)
	}

	// Save failure surfaces as an error and leaves the record paused in DB.
	seedTenant(t, app, "slicehcore00002", "slicehcorekey02", "active")
	seedSubscriptionForPause(t, app, "slicehcore00002", "plus", "paused")
	sub2 := webResumeSub(t, app, "slicehcore00002")
	app.OnRecordUpdateExecute("subscriptions").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced resume save failure")
	})
	if _, _, _, _, err := resumeSubscription(app, sub2, now); err == nil {
		t.Error("save failure must error")
	}
}

func TestSliceH_ResumeHandlerAndScannerFailures(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "slicehresfail01", "slicehresfailk1", "active")
	seedSubscriptionForPause(t, app, "slicehresfail01", "plus", "paused")
	sub := webResumeSub(t, app, "slicehresfail01")
	sub.Set("paused_at", time.Now().UTC().Add(-100*24*time.Hour))
	sub.Set("paused_until", time.Now().UTC().Add(-10*24*time.Hour))
	if err := app.Save(sub); err != nil {
		t.Fatal(err)
	}
	app.OnRecordUpdateExecute("subscriptions").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced resume failure")
	})
	rec := servePost(t, se, "/api/v1/license/resume", "Bearer slicehresfailk1", nil, "")
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("resume save failure: got %d, want 500", rec.Code)
	}
	// Scanner hits the same failure and keeps the record paused.
	runAutoResumeScanner(app)
	if got := webResumeSub(t, app, "slicehresfail01").GetString("status"); got != "paused" {
		t.Errorf("scanner failure mutated status to %q", got)
	}
	// Web resume save failure -> 500.
	token := "sliceh-resfail-token"
	webOtpStore.createSession(hashWebToken(token), "slicehresfail01")
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatal(err)
	}
	rec = sliceHPost(t, mux, webResumePath, "Bearer "+token, "")
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("web resume save failure: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
}

func TestSliceH_AutoResumeScannerEmpty(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	runAutoResumeScanner(app) // no paused subs: quiet no-op
}

func TestSliceH_WebResumeMissingSubscriptions(t *testing.T) {
	app, mux := sliceHMinimalApp(t, map[string]bool{"subscriptions": true})
	defer app.Cleanup()
	seedTenant(t, app, "slicehwebmiss01", "slicehwebmissk1", "active")
	token := "sliceh-webmiss-token"
	webOtpStore.createSession(hashWebToken(token), "slicehwebmiss01")
	rec := sliceHPost(t, mux, webResumePath, "Bearer "+token, "")
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("web resume without subscriptions: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
}

// ── enterprise_trial.go branches ────────────────────────────────────

func TestSliceH_EnterpriseTrialRateLimited(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedApprovalCode(t, app, "ENT-SLICEH-RATE1", "rate@example.com", "unused")
	for i := 0; i < ipRateLimiter.maxPerHr; i++ {
		ipRateLimiter.allow("192.0.2.2")
	}
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatal(err)
	}
	req := httptest.NewRequest(http.MethodPost, "/api/v1/license/enterprise-trial",
		strings.NewReader(`{"approval_code":"ENT-SLICEH-RATE1","email":"rate@example.com"}`))
	req.Header.Set("Content-Type", "application/json")
	req.RemoteAddr = "192.0.2.2:1234"
	rr := httptest.NewRecorder()
	mux.ServeHTTP(rr, req)
	if rr.Code != http.StatusTooManyRequests {
		t.Errorf("rate-limited enterprise trial: got %d, want 429", rr.Code)
	}
	code, _ := app.FindFirstRecordByData("enterprise_approvals", "code", "ENT-SLICEH-RATE1")
	if code.GetString("status") != "unused" {
		t.Errorf("code consumed while rate limited: %q", code.GetString("status"))
	}
}

func TestSliceH_EnterpriseTrialSaveFailures(t *testing.T) {
	// Tenant create failure.
	resetRateLimiters()
	app, se := setupDirectApp(t)
	seedApprovalCode(t, app, "ENT-SLICEH-TENFAIL", "tenfail@example.com", "unused")
	app.OnRecordCreateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced tenant failure")
	})
	rec := servePost(t, se, "/api/v1/license/enterprise-trial", "", nil,
		`{"approval_code":"ENT-SLICEH-TENFAIL","email":"tenfail@example.com"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("tenant save failure: got %d, want 500", rec.Code)
	}
	app.Cleanup()

	// License-key mint failure: code stays unused.
	resetRateLimiters()
	app, se = setupDirectApp(t)
	defer app.Cleanup()
	seedApprovalCode(t, app, "ENT-SLICEH-KEYFAIL", "keyfail@example.com", "unused")
	app.OnRecordCreateExecute("license_keys").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced key failure")
	})
	rec = servePost(t, se, "/api/v1/license/enterprise-trial", "", nil,
		`{"approval_code":"ENT-SLICEH-KEYFAIL","email":"keyfail@example.com"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("key mint failure: got %d, want 500", rec.Code)
	}
	code, _ := app.FindFirstRecordByData("enterprise_approvals", "code", "ENT-SLICEH-KEYFAIL")
	if code.GetString("status") != "unused" {
		t.Errorf("code consumed on mint failure: %q", code.GetString("status"))
	}
}

func TestSliceH_EnterpriseTrialMissingCollections(t *testing.T) {
	// No tenants collection (approvals provisioned by hand).
	app, mux := sliceHMinimalApp(t, map[string]bool{"tenants": true})
	defer app.Cleanup()
	if err := ensureEnterpriseApprovals(app); err != nil {
		t.Fatal(err)
	}
	seedApprovalCode(t, app, "ENT-SLICEH-NOTENANT", "x@example.com", "unused")
	rec := sliceHPost(t, mux, "/api/v1/license/enterprise-trial", "",
		`{"approval_code":"ENT-SLICEH-NOTENANT","email":"x@example.com"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("missing tenants: got %d, want 500: %s", rec.Code, rec.Body.String())
	}

	// No license_keys collection: tenants + approvals only.
	resetRateLimiters()
	initPrivateKey(t)
	bare, err := tests.NewTestApp()
	if err != nil {
		t.Fatal(err)
	}
	defer bare.Cleanup()
	createMinimalCollections(t, bare, map[string]bool{"tenant_machines": true, "subscriptions": true})
	// createMinimalCollections always makes license_keys; delete it.
	lk, err := bare.FindCollectionByNameOrId("license_keys")
	if err != nil {
		t.Fatal(err)
	}
	if err := bare.Delete(lk); err != nil {
		t.Skipf("cannot delete license_keys collection: %v", err)
	}
	if err := ensureEnterpriseApprovals(bare); err != nil {
		t.Fatal(err)
	}
	seedApprovalCode(t, bare, "ENT-SLICEH-NOKEYS", "y@example.com", "unused")
	bare.OnServe().BindFunc(func(se *core.ServeEvent) error {
		se.Router.POST("/api/v1/license/enterprise-trial", handleEnterpriseTrial(bare))
		return se.Next()
	})
	router, err := apis.NewRouter(bare)
	if err != nil {
		t.Fatal(err)
	}
	se := &core.ServeEvent{App: bare, Router: router}
	if err := bare.OnServe().Trigger(se, func(e *core.ServeEvent) error { return nil }); err != nil {
		t.Fatal(err)
	}
	bareMux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatal(err)
	}
	rec = sliceHPost(t, bareMux, "/api/v1/license/enterprise-trial", "",
		`{"approval_code":"ENT-SLICEH-NOKEYS","email":"y@example.com"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("missing license_keys: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
}

// ── trial.go missing-collection / save-failure branches ─────────────

func TestSliceH_TrialClaimMissingCollectionAndSaveFailure(t *testing.T) {
	app, mux := sliceHMinimalApp(t, map[string]bool{})
	defer app.Cleanup()
	rec := sliceHPost(t, mux, trialPath, "",
		`{"hardware_fingerprint":"`+trialFP1+`","platform":"linux","app_version":"1.0"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("missing trial_registrations: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	// recordTrialClaim without its collection degrades to count 1.
	if n, first := recordTrialClaim(app, "a@example.com", trialFP1, "", "OZ-X"); n != 1 || first == "" {
		t.Errorf("missing trial_claims = (%d,%q), want (1, ts)", n, first)
	}

	resetRateLimiters()
	full, se := setupDirectApp(t)
	defer full.Cleanup()
	full.OnRecordCreateExecute("trial_registrations").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced registration failure")
	})
	rec = servePost(t, se, trialPath, "", nil,
		`{"hardware_fingerprint":"`+trialFP1+`","platform":"linux","app_version":"1.0"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("registration save failure: got %d, want 500", rec.Code)
	}
	// recordTrialClaim save failures are non-fatal.
	full.OnRecordCreateExecute("trial_claims").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced claim failure")
	})
	if n, _ := recordTrialClaim(full, "b@example.com", trialFP1, "", "OZ-Y"); n != 1 {
		t.Errorf("claim create failure count = %d, want 1", n)
	}
}

func TestSliceH_RecordTrialClaimUpdateFailure(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	if n, _ := recordTrialClaim(app, "c@example.com", trialFP1, "", "OZ-1"); n != 1 {
		t.Fatalf("first = %d", n)
	}
	app.OnRecordUpdateExecute("trial_claims").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced claim update failure")
	})
	n, first := recordTrialClaim(app, "c@example.com", trialFP1, "", "OZ-2")
	if n != 2 || first == "" {
		t.Errorf("update failure = (%d,%q), want (2, first ts)", n, first)
	}
}
