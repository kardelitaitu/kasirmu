package main

import (
	"errors"
	"net"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
	"github.com/pocketbase/pocketbase/tools/types"
)

// newTrialEmailTestApp creates a test app with trial_email_log collection.
func newTrialEmailTestApp(t *testing.T) *tests.TestApp {
	t.Helper()
	app, _ := tests.NewTestApp()
	collections := []string{
		"tenants", "license_keys", "subscriptions",
		"tenant_machines", "trial_registrations", "trial_claims",
		"trial_email_log",
	}
	for _, name := range collections {
		ensureTestCollection(t, app, name)
	}
	return app
}

func ensureTestCollection(t *testing.T, app *tests.TestApp, name string) {
	t.Helper()
	_, err := app.FindCollectionByNameOrId(name)
	if err == nil {
		return // already exists
	}
	switch name {
	case "tenants":
		c := core.NewBaseCollection("tenants")
		c.Fields.Add(
			&core.AutodateField{Name: "created", OnCreate: true},
			&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true},
			&core.EmailField{Name: "email", Required: true},
			&core.TextField{Name: "phone"},
			&core.TextField{Name: "api_key", Required: true},
			&core.TextField{Name: "api_key_lookup"},
			&core.SelectField{Name: "status", Required: true, Values: []string{"active", "suspended", "revoked"}},
		)
		c.CreateRule = types.Pointer("")
		c.ListRule = types.Pointer("")
		c.ViewRule = types.Pointer("")
		if err := app.Save(c); err != nil {
			t.Fatalf("create tenants: %v", err)
		}
	case "license_keys":
		c := core.NewBaseCollection("license_keys")
		c.Fields.Add(
			&core.AutodateField{Name: "created", OnCreate: true},
			&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true},
			&core.TextField{Name: "key", Required: true},
			&core.SelectField{Name: "tier_key", Required: true, Values: []string{"free", "plus", "pro", "premium", "enterprise"}},
			&core.NumberField{Name: "max_stores"},
			&core.NumberField{Name: "max_pos_instances"},
			&core.TextField{Name: "paddle_sub_id"},
			&core.TextField{Name: "midtrans_sub_id"},
			&core.TextField{Name: "bundle_id"},
			&core.TextField{Name: "payment_provider"},
			&core.BoolField{Name: "is_trial"},
			&core.DateField{Name: "expires_at"},
			&core.DateField{Name: "starts_at"},
			&core.TextField{Name: "tenant_id"},
		)
		c.CreateRule = types.Pointer("")
		c.ListRule = types.Pointer("")
		c.ViewRule = types.Pointer("")
		if err := app.Save(c); err != nil {
			t.Fatalf("create license_keys: %v", err)
		}
	case "subscriptions":
		c := core.NewBaseCollection("subscriptions")
		c.Fields.Add(
			&core.AutodateField{Name: "created", OnCreate: true},
			&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true},
			&core.TextField{Name: "tenant_id", Required: true},
			&core.SelectField{Name: "tier_key", Required: true, Values: []string{"free", "plus", "pro", "premium", "enterprise"}},
			&core.SelectField{Name: "status", Required: true, Values: []string{"active", "expired", "grace_period", "revoked", "paused"}},
			&core.DateField{Name: "starts_at", Required: true},
			&core.DateField{Name: "expires_at", Required: true},
			&core.DateField{Name: "grace_until"},
			&core.TextField{Name: "signed_payload", Required: true},
			&core.TextField{Name: "signature", Required: true},
			&core.TextField{Name: "paddle_sub_id"},
			&core.TextField{Name: "midtrans_sub_id"},
			&core.TextField{Name: "payment_provider"},
			&core.TextField{Name: "bundle_id"},
			&core.BoolField{Name: "is_trial"},
			&core.NumberField{Name: "max_stores"},
			&core.NumberField{Name: "max_pos_instances"},
		)
		c.CreateRule = types.Pointer("")
		c.ListRule = types.Pointer("")
		c.ViewRule = types.Pointer("")
		if err := app.Save(c); err != nil {
			t.Fatalf("create subscriptions: %v", err)
		}
	case "tenant_machines":
		c := core.NewBaseCollection("tenant_machines")
		c.Fields.Add(
			&core.AutodateField{Name: "created", OnCreate: true},
			&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true},
			&core.TextField{Name: "tenant_id", Required: true},
			&core.TextField{Name: "machine_id", Required: true},
		)
		c.CreateRule = types.Pointer("")
		c.ListRule = types.Pointer("")
		c.ViewRule = types.Pointer("")
		if err := app.Save(c); err != nil {
			t.Fatalf("create tenant_machines: %v", err)
		}
	case "trial_registrations":
		c := core.NewBaseCollection("trial_registrations")
		c.Fields.Add(
			&core.AutodateField{Name: "created", OnCreate: true},
			&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true},
			&core.TextField{Name: "claim_hash", Required: true},
			&core.TextField{Name: "tenant_id"},
			&core.TextField{Name: "email"},
			&core.NumberField{Name: "claim_count"},
		)
		c.CreateRule = types.Pointer("")
		c.ListRule = types.Pointer("")
		c.ViewRule = types.Pointer("")
		if err := app.Save(c); err != nil {
			t.Fatalf("create trial_registrations: %v", err)
		}
	case "trial_claims":
		c := core.NewBaseCollection("trial_claims")
		c.Fields.Add(
			&core.AutodateField{Name: "created", OnCreate: true},
			&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true},
			&core.TextField{Name: "claim_hash", Required: true},
			&core.TextField{Name: "tenant_id"},
			&core.TextField{Name: "email"},
			&core.NumberField{Name: "claim_count"},
		)
		c.CreateRule = types.Pointer("")
		c.ListRule = types.Pointer("")
		c.ViewRule = types.Pointer("")
		if err := app.Save(c); err != nil {
			t.Fatalf("create trial_claims: %v", err)
		}
	case "trial_email_log":
		c := core.NewBaseCollection("trial_email_log")
		c.Fields.Add(
			&core.AutodateField{Name: "created", OnCreate: true},
			&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true},
			&core.TextField{Name: "subscription", Required: true, Max: 15},
			&core.NumberField{Name: "day_offset", Required: true},
			&core.DateField{Name: "sent_at", Required: true},
		)
		c.CreateRule = types.Pointer("")
		c.ListRule = types.Pointer("")
		c.ViewRule = types.Pointer("")
		if err := app.Save(c); err != nil {
			t.Fatalf("create trial_email_log: %v", err)
		}
	}
}

// seedTrialTenantAndSub creates a tenant + subscription for testing.
func seedTrialTenantAndSub(t *testing.T, app *tests.TestApp, email, tier string, isTrial bool, startsAt, expiresAt time.Time) string {
	t.Helper()

	// Create tenant.
	tenants, _ := app.FindCollectionByNameOrId("tenants")
	tenant := core.NewRecord(tenants)
	tenant.Set("email", email)
	tenant.Set("api_key", "test-key-"+email)
	tenant.Set("status", "active")
	if err := app.Save(tenant); err != nil {
		t.Fatalf("seed tenant: %v", err)
	}

	// Create subscription.
	subs, _ := app.FindCollectionByNameOrId("subscriptions")
	sub := core.NewRecord(subs)
	sub.Set("tenant_id", tenant.Id)
	sub.Set("tier_key", tier)
	sub.Set("status", "active")
	sub.Set("starts_at", startsAt.Format(time.RFC3339))
	sub.Set("expires_at", expiresAt.Format(time.RFC3339))
	sub.Set("signed_payload", "{}")
	sub.Set("signature", "test-sig")
	sub.Set("is_trial", isTrial)
	if err := app.Save(sub); err != nil {
		t.Fatalf("seed subscription: %v", err)
	}

	return sub.Id
}

func TestBuildTrialEmail(t *testing.T) {
	msg := buildTrialEmail("no-reply@kasir.mu", "user@example.com", "Test Subject", "Hello body")
	s := string(msg)

	if !strings.Contains(s, "From: kasir.mu <no-reply@kasir.mu>") {
		t.Error("missing From header")
	}
	if !strings.Contains(s, "To: user@example.com") {
		t.Error("missing To header")
	}
	if !strings.Contains(s, "Subject: Test Subject") {
		t.Error("missing Subject header")
	}
	if !strings.Contains(s, "Hello body") {
		t.Error("missing body")
	}
	if !strings.Contains(s, "Content-Type: text/plain; charset=utf-8") {
		t.Error("missing MIME type")
	}
}

func TestTrialMilestones_AllSegmentsHaveBothDays(t *testing.T) {
	seen := map[string]map[int]bool{
		"plus": {7: false, 14: false},
		"pro":  {7: false, 14: false},
	}
	for _, m := range trialMilestones {
		if _, ok := seen[m.Segment]; !ok {
			t.Errorf("unexpected segment %q", m.Segment)
			continue
		}
		seen[m.Segment][m.DayOffset] = true
	}
	for seg, days := range seen {
		for day, found := range days {
			if !found {
				t.Errorf("missing milestone for segment=%s day=%d", seg, day)
			}
		}
	}
}

func TestDetectLocale_PhonePrefix(t *testing.T) {
	collection := core.NewBaseCollection("tenants")

	tenant := core.NewRecord(collection)
	tenant.Set("phone", "+628123456789")
	if got := detectLocale(tenant); got != "id" {
		t.Errorf("expected id for +62 phone, got %q", got)
	}

	tenant2 := core.NewRecord(collection)
	tenant2.Set("phone", "+14155551234")
	if got := detectLocale(tenant2); got != "en" {
		t.Errorf("expected en for +1 phone, got %q", got)
	}

	tenant3 := core.NewRecord(collection)
	tenant3.Set("phone", "")
	if got := detectLocale(tenant3); got != "en" {
		t.Errorf("expected en for empty phone, got %q", got)
	}
}

func TestSendTrialEmail_MissingSMTPHost(t *testing.T) {
	os.Unsetenv("OZ_SMTP_HOST")
	err := sendTrialEmail("to@example.com", "Subject", "Body")
	if err == nil {
		t.Error("expected error when OZ_SMTP_HOST is unset")
	}
	if !strings.Contains(err.Error(), "OZ_SMTP_HOST is not configured") {
		t.Errorf("unexpected error: %v", err)
	}
}

func TestEnsureTrialEmailLogCollection(t *testing.T) {
	app, _ := tests.NewTestApp()

	// First call should create it.
	if err := ensureTrialEmailLogCollection(app); err != nil {
		t.Fatalf("first call failed: %v", err)
	}

	// Second call should be idempotent.
	if err := ensureTrialEmailLogCollection(app); err != nil {
		t.Fatalf("second call failed: %v", err)
	}

	// Verify collection exists.
	collection, err := app.FindCollectionByNameOrId("trial_email_log")
	if err != nil {
		t.Fatalf("collection not found: %v", err)
	}
	if collection.Name != "trial_email_log" {
		t.Errorf("wrong collection name: %q", collection.Name)
	}
}

func TestEmailAlreadySent(t *testing.T) {
	app, _ := tests.NewTestApp()
	ensureTestCollection(t, app, "trial_email_log")

	// Create a log entry.
	collection, _ := app.FindCollectionByNameOrId("trial_email_log")
	record := core.NewRecord(collection)
	record.Set("subscription", "sub123")
	record.Set("day_offset", 7)
	record.Set("sent_at", time.Now().UTC().Format(time.RFC3339))
	if err := app.Save(record); err != nil {
		t.Fatalf("save log: %v", err)
	}

	// Should return true for existing entry.
	if !emailAlreadySent(app, "sub123", 7) {
		t.Error("expected emailAlreadySent to return true for existing entry")
	}

	// Should return false for different day.
	if emailAlreadySent(app, "sub123", 14) {
		t.Error("expected emailAlreadySent to return false for different day")
	}

	// Should return false for different subscription.
	if emailAlreadySent(app, "sub456", 7) {
		t.Error("expected emailAlreadySent to return false for different subscription")
	}
}

func TestGetTrialUsageSummary(t *testing.T) {
	collection := core.NewBaseCollection("subscriptions")
	sub := core.NewRecord(collection)
	salesCount, revenue := getTrialUsageSummary(sub)
	if salesCount == "" || revenue == "" {
		t.Error("expected non-empty usage summary")
	}
}

func TestWinBackMilestones_HaveBothDays(t *testing.T) {
	seen := map[int]bool{7: false, 30: false}
	for _, m := range winBackMilestones {
		seen[m.DayOffset] = true
	}
	for day, found := range seen {
		if !found {
			t.Errorf("missing win-back milestone for day %d", day)
		}
	}
}

func TestHashLogKey_Deterministic(t *testing.T) {
	key1 := hashLogKey("winback_7d")
	key2 := hashLogKey("winback_7d")
	if key1 != key2 {
		t.Errorf("hashLogKey not deterministic: %d != %d", key1, key2)
	}
	if key1 >= 0 {
		t.Errorf("expected negative hash, got %d", key1)
	}
}

func TestHashLogKey_DifferentKeysDifferentHashes(t *testing.T) {
	h1 := hashLogKey("winback_7d")
	h2 := hashLogKey("winback_30d")
	if h1 == h2 {
		t.Errorf("different keys produced same hash: %d", h1)
	}
}

func TestWinBackAlreadySent(t *testing.T) {
	app, _ := tests.NewTestApp()
	ensureTestCollection(t, app, "trial_email_log")

	// Create a win-back log entry (negative day_offset).
	collection, _ := app.FindCollectionByNameOrId("trial_email_log")
	record := core.NewRecord(collection)
	record.Set("subscription", "sub-winback")
	record.Set("day_offset", hashLogKey("winback_7d"))
	record.Set("sent_at", time.Now().UTC().Format(time.RFC3339))
	if err := app.Save(record); err != nil {
		t.Fatalf("save log: %v", err)
	}

	// Should return true for existing entry.
	if !winBackAlreadySent(app, "sub-winback", "winback_7d") {
		t.Error("expected winBackAlreadySent to return true")
	}

	// Should return false for different log key.
	if winBackAlreadySent(app, "sub-winback", "winback_30d") {
		t.Error("expected winBackAlreadySent to return false for different key")
	}

	// Should return false for different subscription.
	if winBackAlreadySent(app, "sub-other", "winback_7d") {
		t.Error("expected winBackAlreadySent to return false for different subscription")
	}
}

// seedTrialTenant creates a minimal active tenant for scanner tests.
func seedTrialTenant(t *testing.T, app *tests.TestApp, email, phone string) *core.Record {
	t.Helper()
	col, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("email", email)
	rec.Set("phone", phone)
	rec.Set("api_key", "test-api-key")
	rec.Set("status", "active")
	if err := app.Save(rec); err != nil {
		t.Fatalf("save tenant: %v", err)
	}
	return rec
}

// seedTrialSubscription creates a trial subscription with the given window.
func seedTrialSubscription(t *testing.T, app *tests.TestApp, tenantID, tier string, startsAt, expiresAt time.Time) *core.Record {
	t.Helper()
	col, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatalf("subscriptions collection: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("tenant_id", tenantID)
	rec.Set("tier_key", tier)
	rec.Set("status", "active")
	rec.Set("is_trial", true)
	rec.Set("starts_at", startsAt)
	rec.Set("expires_at", expiresAt)
	rec.Set("signed_payload", "test-payload")
	rec.Set("signature", "test-sig")
	if err := app.Save(rec); err != nil {
		t.Fatalf("save subscription: %v", err)
	}
	return rec
}

// ── LSE-23/24/25 regression: the scanners actually send ──────────────

// TestTrialEmailScanner_SendsDay7Email pins the LSE-23 fix: a trial
// subscription exactly 7 days old must receive its milestone email. The
// old time.Parse(RFC3339, GetString(...)) rejected PocketBase's
// "2006-01-02 15:04:05.000Z" format for EVERY record, so nothing was
// ever sent. Also proves catch-up (LSE-24): the subscription is aged 9
// days, past the day-7 milestone, and still gets exactly one email.
func TestTrialEmailScanner_SendsDay7Email(t *testing.T) {
	if os.Getenv("OZ_SMTP_HOST") != "" {
		t.Setenv("OZ_SMTP_HOST", "")
		defer os.Setenv("OZ_SMTP_HOST", os.Getenv("OZ_SMTP_HOST"))
	}
	addr, captures := runSMTPServer(t, nil, false, testTLSCertPtr(t))
	host, port, _ := net.SplitHostPort(addr)
	t.Setenv("OZ_SMTP_HOST", host)
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")

	app := newTrialEmailTestApp(t)
	defer app.Cleanup()

	tenant := seedTrialTenant(t, app, "trial7@example.com", "+628123456789")
	// 9 days ago → past the day-7 milestone (catch-up), before day-14.
	startsAt := time.Now().UTC().Add(-9 * 24 * time.Hour)
	seedTrialSubscription(t, app, tenant.Id, "plus", startsAt, time.Now().UTC().Add(5*24*time.Hour))

	runTrialEmailScanner(app)

	select {
	case cap := <-captures:
		if len(cap.rcpt) != 1 || cap.rcpt[0] != "trial7@example.com" {
			t.Errorf("rcpt = %v, want [trial7@example.com]", cap.rcpt)
		}
		if subj := string(cap.data); !strings.Contains(subj, "first week") && !strings.Contains(subj, "Minggu pertama") {
			// +62 phone → Indonesian locale is the expected path for this tenant.
			t.Errorf("unexpected email data (want the day-7 subject): %q", subj)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("no email captured — scanner is still broken (LSE-23 regression?)")
	}

	// Idempotency: a second scan must not resend.
	runTrialEmailScanner(app)
	select {
	case extra := <-captures:
		t.Errorf("duplicate email sent on second scan: %v", extra.rcpt)
	case <-time.After(300 * time.Millisecond):
	}
}

// TestSendTrialEmail_RejectsHeaderInjection pins the LSE-25 defense: the
// recipient must be a single well-formed address before it reaches any
// SMTP header or RCPT TO command.
func TestSendTrialEmail_RejectsHeaderInjection(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1") // must fail BEFORE dialing
	for _, bad := range []string{
		"victim@example.com\r\nBcc: attacker@evil.example",
		"victim@example.com, other@example.com",
		"not-an-email",
		"",
	} {
		if err := sendTrialEmail(bad, "S", "B"); err == nil {
			t.Errorf("sendTrialEmail(%q) unexpectedly succeeded", bad)
		}
	}
}

// ── Slice B (2026-12-29): scanner skip/refusal branches, SMTP env
// handling, and the literal-percent template guard ────────────────────

// TestFormatTrialMilestoneBody_LiteralPercent pins the template guard:
// only bodies carrying the %s usage placeholders are Sprintf-rendered. A
// body with a literal percent (e.g. a future "20% off" trial template,
// the same shape the win-back templates already use) must pass through
// untouched instead of being garbled into %!o(...) format noise.
func TestFormatTrialMilestoneBody_LiteralPercent(t *testing.T) {
	if got := formatTrialMilestoneBody("Get 20% off today", "several", "Rp ---", 3); got != "Get 20% off today" {
		t.Errorf("literal-percent body garbled: %q", got)
	}
	if got := formatTrialMilestoneBody("No placeholders here", "several", "Rp ---", 3); got != "No placeholders here" {
		t.Errorf("plain body changed: %q", got)
	}
	want := "sales=12 revenue=Rp 100 days=5"
	if got := formatTrialMilestoneBody("sales=%s revenue=%s days=%d", "12", "Rp 100", 5); got != want {
		t.Errorf("placeholder body = %q, want %q", got, want)
	}
}

// TestIsTrialSubscriptionMarkers pins both trial markers and the
// fail-closed reading of a malformed signed payload.
func TestIsTrialSubscriptionMarkers(t *testing.T) {
	collection := core.NewBaseCollection("subscriptions")
	cases := []struct {
		name    string
		flag    bool
		payload string
		want    bool
	}{
		{"flag only", true, "{}", true},
		{"flag overrides malformed payload", true, "not json", true},
		{"payload marker", false, `{"is_trial":true}`, true},
		{"payload non-trial", false, `{"is_trial":false}`, false},
		{"payload without marker", false, `{"tier_key":"plus"}`, false},
		{"malformed payload", false, "test-payload", false},
		{"empty payload", false, "", false},
		{"string marker is not a bool", false, `{"is_trial":"true"}`, false},
	}
	for _, tc := range cases {
		sub := core.NewRecord(collection)
		sub.Set("is_trial", tc.flag)
		sub.Set("signed_payload", tc.payload)
		if got := isTrialSubscription(sub); got != tc.want {
			t.Errorf("%s: isTrialSubscription = %v, want %v", tc.name, got, tc.want)
		}
	}
}

// TestTrialScannerSkipsIneligibleSubscriptions pins the refusal arms of
// the daily scan: a paid (non-trial) subscription, an enterprise trial
// (no 14-day milestone set exists for it), a trial row with no
// starts_at, and a tenant with no email must all be skipped without
// sending or logging, while an eligible trial in the same scan still
// receives its day-7 email exactly once.
func TestTrialScannerSkipsIneligibleSubscriptions(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	now := time.Now().UTC()
	starts := now.Add(-9 * 24 * time.Hour)
	expires := now.Add(5 * 24 * time.Hour)

	good := seedTrialTenant(t, app, "eligible@example.com", "+14155551234")
	goodSub := seedTrialSubscription(t, app, good.Id, "plus", starts, expires)

	paid := seedTrialTenant(t, app, "paid@example.com", "+14155551235")
	paidSub := seedTrialSubscription(t, app, paid.Id, "plus", starts, expires)
	paidSub.Set("is_trial", false)
	paidSub.Set("signed_payload", "{}")
	if err := app.Save(paidSub); err != nil {
		t.Fatal(err)
	}

	ent := seedTrialTenant(t, app, "enterprise-trial@example.com", "+14155551236")
	entSub := seedTrialSubscription(t, app, ent.Id, "enterprise", starts, expires)

	noStart := seedTrialTenant(t, app, "nostart@example.com", "+14155551237")
	noStartSub := seedTrialSubscription(t, app, noStart.Id, "plus", starts, expires)
	noStartSub.Set("starts_at", time.Time{})
	if err := app.SaveNoValidate(noStartSub); err != nil {
		t.Fatal(err)
	}

	noEmail := seedTrialTenant(t, app, "noemail@example.com", "+14155551238")
	noEmailSub := seedTrialSubscription(t, app, noEmail.Id, "plus", starts, expires)
	noEmail.Set("email", "")
	if err := app.SaveNoValidate(noEmail); err != nil {
		t.Fatal(err)
	}

	runTrialEmailScanner(app)

	got := sliceHDrain(t, captures, 1)
	if len(got[0].rcpt) != 1 || got[0].rcpt[0] != "eligible@example.com" {
		t.Errorf("rcpt = %v, want only the eligible trial", got[0].rcpt)
	}
	select {
	case extra := <-captures:
		t.Errorf("ineligible subscription received email: %v", extra.rcpt)
	case <-time.After(300 * time.Millisecond):
	}
	if !emailAlreadySent(app, goodSub.Id, 7) {
		t.Error("eligible trial day-7 send was not logged")
	}
	for name, sub := range map[string]*core.Record{
		"paid": paidSub, "enterprise": entSub, "no-start": noStartSub, "no-email": noEmailSub,
	} {
		if emailAlreadySent(app, sub.Id, 7) {
			t.Errorf("%s subscription was logged as sent", name)
		}
	}
}

// TestWinBackScannerSkipsIneligibleSubscriptions pins the win-back
// refusal arms: an expired row with no expires_at and a tenant with no
// email are skipped; an eligible expired subscription in the same scan
// still gets its day-7 win-back.
func TestWinBackScannerSkipsIneligibleSubscriptions(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	now := time.Now().UTC()

	good := seedTrialTenant(t, app, "winback-good@example.com", "+14155551234")
	goodSub := sliceHSeedExpiredSub(t, app, good.Id, "expired", now.Add(-8*24*time.Hour))

	noExpiry := seedTrialTenant(t, app, "winback-noexpiry@example.com", "+14155551235")
	noExpirySub := sliceHSeedExpiredSub(t, app, noExpiry.Id, "expired", now.Add(-8*24*time.Hour))
	noExpirySub.Set("expires_at", time.Time{})
	if err := app.SaveNoValidate(noExpirySub); err != nil {
		t.Fatal(err)
	}

	noEmail := seedTrialTenant(t, app, "winback-noemail@example.com", "+14155551236")
	noEmailSub := sliceHSeedExpiredSub(t, app, noEmail.Id, "expired", now.Add(-8*24*time.Hour))
	noEmail.Set("email", "")
	if err := app.SaveNoValidate(noEmail); err != nil {
		t.Fatal(err)
	}

	runWinBackScanner(app)

	got := sliceHDrain(t, captures, 1)
	if len(got[0].rcpt) != 1 || got[0].rcpt[0] != "winback-good@example.com" {
		t.Errorf("rcpt = %v, want only the eligible expired tenant", got[0].rcpt)
	}
	select {
	case extra := <-captures:
		t.Errorf("ineligible subscription received win-back: %v", extra.rcpt)
	case <-time.After(300 * time.Millisecond):
	}
	if !winBackAlreadySent(app, goodSub.Id, "winback_7d") {
		t.Error("eligible win-back send was not logged")
	}
	if winBackAlreadySent(app, noExpirySub.Id, "winback_7d") || winBackAlreadySent(app, noEmailSub.Id, "winback_7d") {
		t.Error("ineligible subscription was logged as sent")
	}
}

// TestWinBackScannerSendFailureDoesNotLog: an SMTP failure must not
// mark the milestone sent, so the next daily scan retries it.
func TestWinBackScannerSendFailureDoesNotLog(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "1") // nothing listens: dial is refused
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	tenant := seedTrialTenant(t, app, "winback-sendfail@example.com", "+14155551234")
	sub := sliceHSeedExpiredSub(t, app, tenant.Id, "expired", time.Now().UTC().Add(-8*24*time.Hour))

	runWinBackScanner(app)

	if winBackAlreadySent(app, sub.Id, "winback_7d") {
		t.Error("failed win-back send must not be logged as sent")
	}
}

// TestWinBackScannerLogFailureStillSends: when the idempotency log
// write fails after a successful send, the email still goes out (the
// duplicate-on-next-scan residual is logged, not fatal).
func TestWinBackScannerLogFailureStillSends(t *testing.T) {
	_, _, captures := sliceHSMTP(t)
	app := newTrialEmailTestApp(t)
	defer app.Cleanup()
	app.OnRecordCreateExecute("trial_email_log").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced trial_email_log failure")
	})
	tenant := seedTrialTenant(t, app, "winback-logfail@example.com", "+14155551234")
	sub := sliceHSeedExpiredSub(t, app, tenant.Id, "expired", time.Now().UTC().Add(-8*24*time.Hour))

	runWinBackScanner(app)

	got := sliceHDrain(t, captures, 1)
	if len(got[0].rcpt) != 1 || got[0].rcpt[0] != "winback-logfail@example.com" {
		t.Errorf("rcpt = %v, want the win-back recipient", got[0].rcpt)
	}
	if winBackAlreadySent(app, sub.Id, "winback_7d") {
		t.Error("log row exists despite the forced log failure")
	}
}

// TestSendTrialEmailEnvDefaultsAndTrimming pins the operator-env
// contract: an unset port defaults to 587, and whitespace around the
// host/port/from values is trimmed before dialing or rendering headers.
func TestSendTrialEmailEnvDefaultsAndTrimming(t *testing.T) {
	// Default port: dialing 127.0.0.1 with no port configured must
	// target 587 (the error names the address either way).
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "")
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "")
	if err := sendTrialEmail("to@example.com", "Subj", "Body"); err == nil ||
		!strings.Contains(err.Error(), "587") {
		t.Errorf("default-port send: err = %v, want a 587 dial/relay error", err)
	}

	host, port, captures := sliceHSMTP(t)
	t.Setenv("OZ_SMTP_HOST", "  "+host+"  ")
	t.Setenv("OZ_SMTP_PORT", "  "+port+"  ")
	t.Setenv("OZ_SMTP_FROM", "  alerts@kasir.mu  ")
	if err := sendTrialEmail("to@example.com", "Subj", "Body"); err != nil {
		t.Fatalf("trimmed-env send: %v", err)
	}
	got := sliceHDrain(t, captures, 1)
	if got[0].from != "alerts@kasir.mu" {
		t.Errorf("MAIL FROM = %q, want trimmed alerts@kasir.mu", got[0].from)
	}
	if !strings.Contains(string(got[0].data), "From: kasir.mu <alerts@kasir.mu>") {
		t.Errorf("From header not trimmed/rendered:\n%s", got[0].data)
	}
}
