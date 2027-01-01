package main

// Coverage wave 2, slice I: the alert scanner's delivery, dedup and refusal
// arms (ADR #57 §2.4). The existing scanner tests pin the escalation rule and
// the cooldown keying; these pin what happens around an actual send — a
// delivered alert starts exactly one cooldown, a refused/failed delivery
// starts none, and a second scan of a standing condition mails nobody again.
// All SMTP traffic goes to the in-process fake relay (smtp_mail_test.go);
// nothing here touches a real network.

import (
	"net"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tools/types"
)

// setFakeAlertSMTP points the alert sender at the in-process relay and
// returns its capture channel. reject=true makes the relay refuse MAIL FROM
// permanently, the way a real relay refuses an unverified sender.
func setFakeAlertSMTP(t *testing.T, reject bool) chan smtpCapture {
	t.Helper()
	addr, captures := runSMTPServer(t, nil, reject, testTLSCertPtr(t))
	host, port, err := net.SplitHostPort(addr)
	if err != nil {
		t.Fatalf("split fake relay addr: %v", err)
	}
	t.Setenv("OZ_SMTP_HOST", host)
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_FROM", "alerts@test.com")
	t.Setenv("OZ_SMTP_USER", "alert-user")
	t.Setenv("OZ_SMTP_PASSWORD", "alert-pass")
	t.Setenv("OZ_ADMIN_EMAIL", "ops@test.com")
	return captures
}

func expectAlertCapture(t *testing.T, captures chan smtpCapture) smtpCapture {
	t.Helper()
	select {
	case cap := <-captures:
		return cap
	case <-time.After(5 * time.Second):
		t.Fatal("timed out waiting for the alert email")
		return smtpCapture{}
	}
}

func expectNoAlertCapture(t *testing.T, captures chan smtpCapture, why string) {
	t.Helper()
	// Sends are synchronous, so by the time the caller returns any capture is
	// already queued or in flight from the relay goroutine's QUIT handler.
	time.Sleep(100 * time.Millisecond)
	if n := len(captures); n != 0 {
		t.Errorf("%s: %d unexpected alert email(s) captured", why, n)
	}
}

// ── Delivery starts the cooldown; failure/refusal does not ───────

func TestBuildIntegrityAlert_DeliveredAlertStartsCooldownAndDedupes(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	captures := setFakeAlertSMTP(t, false)
	tenant := seedLifecycleTenant(t, app, "alertdelivered@test.com", "active")
	now := time.Now().UTC()
	env := &buildIntegrityAlertEnv{to: "ops@test.com", smtpEnabled: true, now: now}
	finding := buildIntegrityFinding{
		tenantID: tenant.Id, email: "alertdelivered@test.com",
		condition: buildVerdictMismatch, reports: 2, devices: []string{"dev-1"},
	}

	if !alertBuildIntegrityFinding(app, env, finding) {
		t.Fatal("a deliverable alert must report as sent")
	}
	cap := expectAlertCapture(t, captures)
	if cap.from != "alerts@test.com" {
		t.Errorf("envelope from = %q, want the configured sender", cap.from)
	}
	if len(cap.rcpt) != 1 || cap.rcpt[0] != "ops@test.com" {
		t.Errorf("envelope rcpt = %v, want [ops@test.com]", cap.rcpt)
	}
	if cap.authUsr != "alert-user" {
		t.Errorf("smtp auth user = %q, want the configured user", cap.authUsr)
	}
	if !strings.Contains(string(cap.data), "Subject: kasir.mu: build integrity mismatch detected") {
		t.Errorf("captured message lacks the mismatch subject:\n%s", cap.data)
	}
	if !suppressedByCooldown(app, tenant.Id, buildVerdictMismatch, now.Add(time.Minute)) {
		t.Error("a delivered alert must start the cooldown")
	}

	// The standing condition on the next scan: suppressed, no second email.
	env.now = now.Add(time.Hour)
	if alertBuildIntegrityFinding(app, env, finding) {
		t.Error("a repeat inside the cooldown must not send again")
	}
	expectNoAlertCapture(t, captures, "cooldown repeat")
}

func TestBuildIntegrityAlert_RefusedDeliveryStartsNoCooldown(t *testing.T) {
	// The relay permanently refuses the sender. Nobody was told, so the
	// finding must stay reportable on the next scan — recording state here
	// would hide it for a week behind an email that never left.
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	setFakeAlertSMTP(t, true)
	tenant := seedLifecycleTenant(t, app, "alertrefused@test.com", "active")
	now := time.Now().UTC()
	env := &buildIntegrityAlertEnv{to: "ops@test.com", smtpEnabled: true, now: now}

	if alertBuildIntegrityFinding(app, env, buildIntegrityFinding{
		tenantID: tenant.Id, condition: buildVerdictMismatch, reports: 1,
	}) {
		t.Error("a refused delivery must not report as sent")
	}
	if suppressedByCooldown(app, tenant.Id, buildVerdictMismatch, now.Add(time.Minute)) {
		t.Error("a refused delivery must not start a cooldown")
	}
}

func TestQuotaAlert_DeliveredAlertStartsCooldownAndDedupes(t *testing.T) {
	// Regression: the quota condition was recorded into a select field whose
	// values never included it, so the state write failed validation, was
	// logged and dropped, and an over-quota tenant re-alerted on EVERY scan
	// instead of weekly. The delivered alert must dedupe like the others.
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	captures := setFakeAlertSMTP(t, false)
	tenant := seedLifecycleTenant(t, app, "quotaalertdelivered@test.com", "active")
	now := time.Now().UTC()
	env := &buildIntegrityAlertEnv{to: "ops@test.com", smtpEnabled: true, now: now}
	over := tenantOverQuota{tenantID: tenant.Id, email: "quotaalertdelivered@test.com", active: 3, cap: 2, tierKey: "pro"}

	if !alertTenantOverPosQuota(app, env, over) {
		t.Fatal("a deliverable quota alert must report as sent")
	}
	cap := expectAlertCapture(t, captures)
	if !strings.Contains(string(cap.data), "more terminals than their tier allows") {
		t.Errorf("captured message lacks the quota subject:\n%s", cap.data)
	}
	if !suppressedByCooldown(app, tenant.Id, quotaAlertCondition, now.Add(time.Minute)) {
		t.Fatal("a delivered quota alert must start its cooldown")
	}

	env.now = now.Add(time.Hour)
	if alertTenantOverPosQuota(app, env, over) {
		t.Error("a quota repeat inside the cooldown must not send again")
	}
	expectNoAlertCapture(t, captures, "quota cooldown repeat")
}

func TestQuotaAlert_RefusedDeliveryStartsNoCooldown(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	setFakeAlertSMTP(t, true)
	tenant := seedLifecycleTenant(t, app, "quotaalertrefused@test.com", "active")
	now := time.Now().UTC()
	env := &buildIntegrityAlertEnv{to: "ops@test.com", smtpEnabled: true, now: now}

	if alertTenantOverPosQuota(app, env, tenantOverQuota{
		tenantID: tenant.Id, active: 3, cap: 2, tierKey: "pro",
	}) {
		t.Error("a refused quota delivery must not report as sent")
	}
	if suppressedByCooldown(app, tenant.Id, quotaAlertCondition, now.Add(time.Minute)) {
		t.Error("a refused quota delivery must not start a cooldown")
	}
}

// ── The whole scan, end to end ───────────────────────────────────

func TestBuildIntegrityScanner_AlertsOncePerConditionThenDedupes(t *testing.T) {
	// One tenant per signal: mismatch, persistent unknown, over quota. The
	// first scan mails three distinct alerts; the second scan of the same
	// standing conditions mails none (the weekly cooldown is the throttle).
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	captures := setFakeAlertSMTP(t, false)
	now := time.Now().UTC()

	mismatchTenant := seedLifecycleTenant(t, app, "scanmismatch@test.com", "active")
	seedIntegrityReport(t, app, mismatchTenant.Id, "dev-1", buildVerdictMismatch, now)

	unknownTenant := seedLifecycleTenant(t, app, "scanunknown@test.com", "active")
	for i := 0; i < buildIntegrityUnknownThreshold; i++ {
		seedIntegrityReport(t, app, unknownTenant.Id, "dev-2", buildVerdictUnknown, now)
	}

	quotaTenant := seedLifecycleTenant(t, app, "scanquota@test.com", "active")
	seedSubscriptionWithLimits(t, app, quotaTenant.Id, "pro", "active", 1, 1, "[]")
	seedQuotaMachine(t, app, quotaTenant.Id, quotaDevA, false)
	seedQuotaMachine(t, app, quotaTenant.Id, quotaDevB, false)

	runBuildIntegrityScanner(app)
	subjects := map[string]bool{}
	for i := 0; i < 3; i++ {
		data := string(expectAlertCapture(t, captures).data)
		for _, line := range strings.Split(data, "\r\n") {
			if strings.HasPrefix(line, "Subject: ") {
				subjects[line] = true
			}
		}
	}
	if len(subjects) != 3 {
		t.Errorf("first scan sent %d distinct subjects, want 3: %v", len(subjects), subjects)
	}

	runBuildIntegrityScanner(app)
	expectNoAlertCapture(t, captures, "second scan of standing conditions")
}

func TestBuildIntegrityScanner_NoSmtpScanRecordsNothing(t *testing.T) {
	// With no relay the scan still runs and logs, but records no cooldown, so
	// configuring SMTP later does not find the finding already "handled".
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_SMTP_HOST", "")
	t.Setenv("OZ_ADMIN_EMAIL", "ops@test.com")
	tenant := seedLifecycleTenant(t, app, "scannosmtp@test.com", "active")
	seedIntegrityReport(t, app, tenant.Id, "dev-1", buildVerdictMismatch, time.Now().UTC())

	runBuildIntegrityScanner(app)

	if suppressedByCooldown(app, tenant.Id, buildVerdictMismatch, time.Now().UTC()) {
		t.Error("a log-only scan must not start a cooldown")
	}
}

func TestBuildIntegrityScanner_MissingReportStoreFailsSafe(t *testing.T) {
	// A misconfigured deployment without the report collection: the scan logs
	// and returns rather than panicking the daily goroutine.
	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer app.Cleanup()
	t.Setenv("OZ_SMTP_HOST", "")

	runBuildIntegrityScanner(app) // must not panic

	if _, _, err := collectBuildIntegrityFindings(app, time.Now().UTC()); err == nil {
		t.Error("collecting without the report store must surface an error")
	}
}

// ── Cooldown state edges ─────────────────────────────────────────

func TestCooldown_BoundaryFutureAndZeroStampsDoNotSuppress(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "cooldownedges@test.com", "active")
	now := time.Now().UTC().Truncate(time.Second)

	recordBuildIntegrityAlert(app, buildIntegrityFinding{
		tenantID: tenant.Id, condition: buildVerdictMismatch,
	}, now)
	if !suppressedByCooldown(app, tenant.Id, buildVerdictMismatch, now.Add(buildIntegrityAlertCooldown-time.Second)) {
		t.Error("one second inside the cooldown must still suppress")
	}
	if suppressedByCooldown(app, tenant.Id, buildVerdictMismatch, now.Add(buildIntegrityAlertCooldown)) {
		t.Error("exactly at the cooldown boundary the condition must re-alert")
	}

	// A future stamp cannot be a real past alert (clock moved backwards, or a
	// poisoned row). Treating it as fresh would suppress for cooldown+skew;
	// the alert path fails open instead.
	recordBuildIntegrityAlert(app, buildIntegrityFinding{
		tenantID: tenant.Id, condition: buildVerdictUnknownPersistent,
	}, now.Add(30*24*time.Hour))
	if suppressedByCooldown(app, tenant.Id, buildVerdictUnknownPersistent, now) {
		t.Error("a future-dated alert stamp must not suppress a real alert")
	}

	// A state row with no stamp at all is not an alert that happened.
	coll, err := app.FindCollectionByNameOrId(buildIntegrityAlertStateCollection)
	if err != nil {
		t.Fatalf("alert state collection: %v", err)
	}
	unstampedTenant := seedLifecycleTenant(t, app, "cooldownunstamped@test.com", "active")
	rec := core.NewRecord(coll)
	rec.Set("tenant_id", unstampedTenant.Id)
	rec.Set("condition", buildVerdictMismatch)
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed unstamped state: %v", err)
	}
	if suppressedByCooldown(app, unstampedTenant.Id, buildVerdictMismatch, now) {
		t.Error("an unstamped state row must not suppress")
	}
}

func TestRecordBuildIntegrityAlert_UpdatesTheSameRowInPlace(t *testing.T) {
	// Re-alerting after the cooldown lapses moves the one row's stamp; a
	// second row for the same tenant+condition would make the lookup's answer
	// depend on which row the query happens to return first.
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "cooldownupdate@test.com", "active")
	now := time.Now().UTC().Truncate(time.Second)
	finding := buildIntegrityFinding{tenantID: tenant.Id, condition: buildVerdictMismatch}

	recordBuildIntegrityAlert(app, finding, now)
	later := now.Add(buildIntegrityAlertCooldown + time.Hour)
	recordBuildIntegrityAlert(app, finding, later)

	rows, err := app.FindRecordsByFilter(buildIntegrityAlertStateCollection,
		"tenant_id = {:t}", "", 0, 0, map[string]any{"t": tenant.Id})
	if err != nil {
		t.Fatalf("read alert state: %v", err)
	}
	if len(rows) != 1 {
		t.Fatalf("expected one state row after two alerts, got %d", len(rows))
	}
	if !suppressedByCooldown(app, tenant.Id, buildVerdictMismatch, later.Add(time.Hour)) {
		t.Error("the refreshed stamp must suppress from the second alert")
	}
}

func TestRecordBuildIntegrityAlert_UnknownConditionIsRefused(t *testing.T) {
	// The condition vocabulary is closed: a typo'd condition must not create
	// state the scanner will never consult (and never clean up).
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "cooldownbogus@test.com", "active")
	now := time.Now().UTC()

	recordBuildIntegrityAlert(app, buildIntegrityFinding{
		tenantID: tenant.Id, condition: "not_a_condition",
	}, now)

	if suppressedByCooldown(app, tenant.Id, "not_a_condition", now) {
		t.Error("an unknown condition must not be recorded")
	}
	rows, err := app.FindRecordsByFilter(buildIntegrityAlertStateCollection,
		"tenant_id = {:t}", "", 0, 0, map[string]any{"t": tenant.Id})
	if err != nil {
		t.Fatalf("read alert state: %v", err)
	}
	if len(rows) != 0 {
		t.Errorf("expected no state rows, got %d", len(rows))
	}
}

func TestAlertState_MissingCollectionFailsOpen(t *testing.T) {
	// No state store: nothing is suppressed and recording is a logged no-op,
	// never a panic in the scanner goroutine.
	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer app.Cleanup()
	now := time.Now().UTC()

	if suppressedByCooldown(app, "tenant-x", buildVerdictMismatch, now) {
		t.Error("a missing state store must not suppress alerts")
	}
	recordBuildIntegrityAlert(app, buildIntegrityFinding{
		tenantID: "tenant-x", condition: buildVerdictMismatch,
	}, now) // must not panic
}

// ── Alert-state store creation and legacy repair ─────────────────

func TestEnsureBuildIntegrityAlertState_CreatesWithEveryCondition(t *testing.T) {
	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer app.Cleanup()

	if err := ensureBuildIntegrityAlertState(app); err != nil {
		t.Fatalf("ensure alert state: %v", err)
	}
	coll, err := app.FindCollectionByNameOrId(buildIntegrityAlertStateCollection)
	if err != nil {
		t.Fatalf("alert state collection: %v", err)
	}
	field, ok := coll.Fields.GetByName("condition").(*core.SelectField)
	if !ok {
		t.Fatal("condition field is not a select field")
	}
	for _, want := range []string{buildVerdictMismatch, buildVerdictUnknownPersistent, quotaAlertCondition} {
		found := false
		for _, v := range field.Values {
			if v == want {
				found = true
			}
		}
		if !found {
			t.Errorf("condition values %v missing %q — its cooldown could never be recorded", field.Values, want)
		}
	}
	if coll.ListRule != nil || coll.CreateRule != nil || coll.UpdateRule != nil || coll.DeleteRule != nil {
		t.Error("alert state must be superuser-only (a writable future stamp suppresses real alerts)")
	}
	// Idempotent on the second boot.
	if err := ensureBuildIntegrityAlertState(app); err != nil {
		t.Fatalf("ensure alert state again: %v", err)
	}
}

func TestEnsureBuildIntegrityAlertState_RepairsLegacyCollection(t *testing.T) {
	// A deployment whose collection predates the quota signal: the select
	// lacks the quota value and the rules are public. Boot must repair both,
	// or quota alerts mail daily and anyone can write a suppressing stamp.
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(buildIntegrityAlertStateCollection)
	if err != nil {
		t.Fatalf("alert state collection: %v", err)
	}
	field := coll.Fields.GetByName("condition").(*core.SelectField)
	kept := field.Values[:0]
	for _, v := range field.Values {
		if v != quotaAlertCondition {
			kept = append(kept, v)
		}
	}
	field.Values = kept
	coll.ListRule = types.Pointer("")
	coll.CreateRule = types.Pointer("")
	if err := app.Save(coll); err != nil {
		t.Fatalf("simulate legacy collection: %v", err)
	}

	if err := ensureBuildIntegrityAlertState(app); err != nil {
		t.Fatalf("ensure alert state: %v", err)
	}

	repaired, err := app.FindCollectionByNameOrId(buildIntegrityAlertStateCollection)
	if err != nil {
		t.Fatalf("repaired collection: %v", err)
	}
	values := repaired.Fields.GetByName("condition").(*core.SelectField).Values
	found := false
	for _, v := range values {
		if v == quotaAlertCondition {
			found = true
		}
	}
	if !found {
		t.Errorf("legacy condition values %v still missing %q", values, quotaAlertCondition)
	}
	if repaired.ListRule != nil || repaired.CreateRule != nil {
		t.Error("legacy public rules must be normalized to superuser-only")
	}

	// And the repaired store actually records a quota cooldown.
	tenant := seedLifecycleTenant(t, app, "legacyquota@test.com", "active")
	now := time.Now().UTC()
	recordBuildIntegrityAlert(app, buildIntegrityFinding{
		tenantID: tenant.Id, condition: quotaAlertCondition,
	}, now)
	if !suppressedByCooldown(app, tenant.Id, quotaAlertCondition, now.Add(time.Minute)) {
		t.Error("a repaired legacy store must record the quota cooldown")
	}
}

func TestEnsureBuildIntegrityAlertState_RestoresMissingConditionField(t *testing.T) {
	// A legacy collection that lost the condition field entirely (partial
	// migration, manual schema edit): boot restores it with every value, or
	// no cooldown could ever be recorded again.
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(buildIntegrityAlertStateCollection)
	if err != nil {
		t.Fatalf("alert state collection: %v", err)
	}
	coll.Fields.RemoveByName("condition")
	coll.Indexes = nil // the unique index names the dropped column
	if err := app.Save(coll); err != nil {
		t.Fatalf("simulate missing condition field: %v", err)
	}

	if err := ensureBuildIntegrityAlertState(app); err != nil {
		t.Fatalf("ensure alert state: %v", err)
	}
	repaired, err := app.FindCollectionByNameOrId(buildIntegrityAlertStateCollection)
	if err != nil {
		t.Fatalf("repaired collection: %v", err)
	}
	field, ok := repaired.Fields.GetByName("condition").(*core.SelectField)
	if !ok {
		t.Fatal("condition field was not restored as a select field")
	}
	if len(field.Values) != 3 {
		t.Errorf("restored condition values = %v, want all three conditions", field.Values)
	}
}

// ── Report store creation ────────────────────────────────────────

func TestEnsureBuildIntegrityReports_CreatesAndIsIdempotent(t *testing.T) {
	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer app.Cleanup()

	if err := ensureBuildIntegrityReports(app); err != nil {
		t.Fatalf("ensure reports: %v", err)
	}
	coll, err := app.FindCollectionByNameOrId(buildIntegrityCollection)
	if err != nil {
		t.Fatalf("reports collection: %v", err)
	}
	if coll.ListRule != nil || coll.CreateRule != nil || coll.UpdateRule != nil || coll.DeleteRule != nil {
		t.Error("report rows name tenants and devices and must be superuser-only")
	}
	verdict := coll.Fields.GetByName("verdict").(*core.SelectField)
	if len(verdict.Values) != 2 {
		t.Errorf("verdict values = %v, want mismatch+unknown only (valid is never stored)", verdict.Values)
	}
	if err := ensureBuildIntegrityReports(app); err != nil {
		t.Fatalf("ensure reports again: %v", err)
	}
}

func TestEnsureBuildIntegrityReports_WithoutTenantsRefuses(t *testing.T) {
	// The tenant relation cannot be built without the tenants collection;
	// that is a boot-time error, not a silently half-created store.
	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{
		"tenants": true, "tenant_machines": true, "subscriptions": true,
	})
	defer app.Cleanup()

	if err := ensureBuildIntegrityReports(app); err == nil {
		t.Error("creating the report store without tenants must fail")
	}
}

// ── Grouping, recipient and rendering edges ──────────────────────

func TestGroupBuildIntegrityFindings_SkipsAnonymousRowsAndSortsDevices(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "groupedges@test.com", "active")
	coll, err := app.FindCollectionByNameOrId(buildIntegrityCollection)
	if err != nil {
		t.Fatalf("reports collection: %v", err)
	}
	mk := func(tenantID, device string) *core.Record {
		rec := core.NewRecord(coll)
		rec.Set("tenant_id", tenantID)
		rec.Set("machine_id", device)
		rec.Set("verdict", buildVerdictMismatch)
		return rec
	}

	findings := groupBuildIntegrityFindings(app, []*core.Record{
		mk("", "dev-ghost"),        // no tenant: not attributable, skipped
		mk(tenant.Id, "dev-z"),     //
		mk(tenant.Id, ""),          // device-less report still counts
		mk(tenant.Id, "dev-a"),     //
		mk(tenant.Id, "dev-z"),     // duplicate device deduped
		mk("missing-tenant", "d1"), // tenant row gone: finding survives, no email
	}, buildVerdictMismatch)

	if len(findings) != 2 {
		t.Fatalf("expected 2 findings, got %d: %+v", len(findings), findings)
	}
	if findings[0].tenantID != tenant.Id || findings[0].reports != 4 {
		t.Errorf("first finding = %+v, want the seeded tenant with 4 reports", findings[0])
	}
	if got := strings.Join(findings[0].devices, ","); got != "dev-a,dev-z" {
		t.Errorf("devices = %q, want sorted and deduped dev-a,dev-z", got)
	}
	if findings[0].email != "groupedges@test.com" {
		t.Errorf("email = %q, want the tenant contact", findings[0].email)
	}
	if findings[1].email != "" {
		t.Errorf("missing tenant email = %q, want empty (finding kept, address absent)", findings[1].email)
	}
	if got := tenantEmailFor(app, "missing-tenant"); got != "" {
		t.Errorf("tenantEmailFor(missing) = %q, want empty", got)
	}
}

func TestAdminAlertRecipient_EnvOverrideAndDefault(t *testing.T) {
	t.Setenv("OZ_ADMIN_EMAIL", "  ops@test.com  ")
	if got := adminAlertRecipient(); got != "ops@test.com" {
		t.Errorf("recipient = %q, want the trimmed env value", got)
	}
	t.Setenv("OZ_ADMIN_EMAIL", "   ")
	if got := adminAlertRecipient(); got != defaultAdminEmail {
		t.Errorf("blank env recipient = %q, want the default operator address", got)
	}
}

func TestRenderAlerts_MissingEmailDevicesAndUnknownCondition(t *testing.T) {
	subject, body := renderBuildIntegrityAlert(buildIntegrityFinding{
		tenantID: "t1", condition: buildVerdictMismatch, reports: 1,
	})
	if !strings.Contains(body, "(no email on record)") || !strings.Contains(body, "Devices:  none reported") {
		t.Errorf("mismatch body must name the absent email/devices:\n%s", body)
	}
	if subject == "" {
		t.Error("mismatch subject must not be empty")
	}

	// A condition the renderer does not know still produces a readable,
	// non-accusatory fallback rather than an empty email.
	subject, body = renderBuildIntegrityAlert(buildIntegrityFinding{
		tenantID: "t1", condition: "future_condition", reports: 3,
	})
	if !strings.Contains(subject, "build integrity finding") || !strings.Contains(body, "future_condition") {
		t.Errorf("fallback render = %q / %q", subject, body)
	}

	_, body = renderQuotaAlert(tenantOverQuota{tenantID: "t1", active: 2, cap: 1, tierKey: "plus"})
	if !strings.Contains(body, "(no email on record)") {
		t.Errorf("quota body must name the absent email:\n%s", body)
	}
}

// ── Sender envelope and env handling ─────────────────────────────

func TestSendBuildIntegrityAlert_NoHostIsAnError(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "   ")
	if err := sendBuildIntegrityAlert("ops@test.com", "s", "b"); err == nil {
		t.Error("sending without a relay host must error, not silently drop")
	}
}

func TestSendBuildIntegrityAlert_DefaultsSenderAndPort(t *testing.T) {
	// Sender unset: the shared default identity is used (the relay probe at
	// boot verifies that identity, so the alert path must use the same one).
	captures := setFakeAlertSMTP(t, false)
	t.Setenv("OZ_SMTP_FROM", "")
	t.Setenv("OZ_SMTP_USER", "")
	if err := sendBuildIntegrityAlert("ops@test.com", "subject-x", "body-x"); err != nil {
		t.Fatalf("send with default sender: %v", err)
	}
	cap := expectAlertCapture(t, captures)
	if cap.from != smtpDefaultFrom {
		t.Errorf("envelope from = %q, want the default sender %q", cap.from, smtpDefaultFrom)
	}
	if !strings.Contains(string(cap.data), "From: kasir.mu Security <"+smtpDefaultFrom+">") {
		t.Errorf("message From header lacks the default sender:\n%s", cap.data)
	}

	// Port unset: 587 (submission) is attempted. Dialing a closed loopback
	// port proves the default without any real network.
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "")
	err := sendBuildIntegrityAlert("ops@test.com", "s", "b")
	if err == nil || !strings.Contains(err.Error(), "587") {
		t.Errorf("default-port send error = %v, want a dial failure naming 587", err)
	}
}

func TestBuildBuildIntegrityAlertEmail_HeadersAndBody(t *testing.T) {
	msg := string(buildBuildIntegrityAlertEmail("from@test.com", "to@test.com", "subj", "line1\nline2"))
	for _, want := range []string{
		"From: kasir.mu Security <from@test.com>\r\n",
		"To: to@test.com\r\n",
		"Subject: subj\r\n",
		"MIME-Version: 1.0\r\n",
		"Content-Type: text/plain; charset=utf-8\r\n",
		"Date: ",
		"\r\n\r\nline1\nline2",
	} {
		if !strings.Contains(msg, want) {
			t.Errorf("message missing %q:\n%s", want, msg)
		}
	}
}

// ── Scheduler timing ─────────────────────────────────────────────

func TestNextBuildIntegrityScan_DailyEightUTC(t *testing.T) {
	cases := []struct {
		now  string
		want string
	}{
		{"2026-12-28T00:00:00Z", "2026-12-28T08:00:00Z"},
		{"2026-12-28T07:59:59Z", "2026-12-28T08:00:00Z"},
		{"2026-12-28T08:00:00Z", "2026-12-29T08:00:00Z"},
		{"2026-12-28T23:30:00Z", "2026-12-29T08:00:00Z"},
		{"2026-12-31T09:00:00Z", "2027-01-01T08:00:00Z"}, // fixed-date: next-alert table input/output
	}
	for _, c := range cases {
		now, _ := time.Parse(time.RFC3339, c.now)
		if got := nextBuildIntegrityScan(now).Format(time.RFC3339); got != c.want {
			t.Errorf("next scan after %s = %s, want %s", c.now, got, c.want)
		}
	}
}

// ── Device identity trimming (refusal cannot be padded away) ─────

func TestDeviceMismatch_PaddedMachineIDCannotEvadeRefusal(t *testing.T) {
	// The stored verdict and the renewal lookup must agree on the device
	// identity spelling: padding the machine_id on either side previously
	// made the mismatch row invisible to the §2.5 refusal.
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "paddeddevice@test.com", "active")
	// Seed a pin so the unrelated report classifies as a mismatch (with an
	// empty pin set it would be `unknown`, which never refuses).
	chanColl, err := app.FindCollectionByNameOrId(releaseChannelsCollection)
	if err != nil {
		t.Fatalf("release channels: %v", err)
	}
	chanRec := core.NewRecord(chanColl)
	chanRec.Set("channel", defaultReleaseChannel)
	chanRec.Set("accepted_pins", []string{pinned})
	if err := app.Save(chanRec); err != nil {
		t.Fatalf("seed pin: %v", err)
	}

	// Report recorded with a padded id (status path), renewal asks unpadded.
	recordBuildIntegrity(app, tenant.Id, "  padded-dev  ", unrelated)
	if !deviceHasFingerprintMismatch(app, "padded-dev") {
		t.Error("a mismatch recorded under a padded machine_id must still refuse the device")
	}
	// And the reverse: clean record, padded lookup.
	seedBuildIntegrityReport(t, app, tenant.Id, "clean-spelling-dev", buildVerdictMismatch)
	if !deviceHasFingerprintMismatch(app, "  clean-spelling-dev\t") {
		t.Error("a padded machine_id lookup must still find the mismatch")
	}
	if deviceHasFingerprintMismatch(app, "   ") {
		t.Error("a whitespace-only machine_id asserts no identity and must fail open")
	}

	// The stored row itself carries the trimmed identity, so grouping and
	// the operator queue show one device, not spelling variants.
	rows, err := app.FindRecordsByFilter(buildIntegrityCollection,
		"tenant_id = {:t}", "", 0, 0, map[string]any{"t": tenant.Id})
	if err != nil {
		t.Fatalf("read reports: %v", err)
	}
	for _, r := range rows {
		if id := r.GetString("machine_id"); id != strings.TrimSpace(id) {
			t.Errorf("stored machine_id %q is not trimmed", id)
		}
	}
}

func TestRecordBuildIntegrity_MissingStoreAndBadTenantDropSafely(t *testing.T) {
	// Best-effort recording: a missing store or an unresolvable tenant logs
	// and drops the verdict; it must never fail the status response path.
	app, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer app.Cleanup()
	recordBuildIntegrity(app, "tenant-x", "dev-1", unrelated) // must not panic

	app2, _ := dashboardMux(t)
	defer app2.Cleanup()
	recordBuildIntegrity(app2, "no-such-tenant", "dev-1", unrelated) // relation refusal, logged
	rows, err := app2.FindRecordsByFilter(buildIntegrityCollection, "machine_id = {:m}", "", 0, 0,
		map[string]any{"m": "dev-1"})
	if err != nil {
		t.Fatalf("read reports: %v", err)
	}
	if len(rows) != 0 {
		t.Errorf("a report for a nonexistent tenant must not be stored, got %d rows", len(rows))
	}
}

func TestPinnedFingerprintsForChannel_UnknownChannelFailsOpen(t *testing.T) {
	// No pin row: empty set, which classifies unknown — a storage gap must
	// never manufacture a mismatch against the fleet.
	app, _ := dashboardMux(t)
	defer app.Cleanup()

	if pins := pinnedFingerprintsForChannel(app, "no-such-channel"); len(pins) != 0 {
		t.Errorf("unknown channel pins = %v, want empty", pins)
	}
	coll, err := app.FindCollectionByNameOrId(releaseChannelsCollection)
	if err != nil {
		t.Fatalf("release channels: %v", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("channel", defaultReleaseChannel)
	rec.Set("accepted_pins", []string{pinned, unrelated})
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed pins: %v", err)
	}
	pins := pinnedFingerprintsForChannel(app, defaultReleaseChannel)
	if len(pins) != 2 {
		t.Errorf("pinned set = %v, want both seeded pins", pins)
	}
}
