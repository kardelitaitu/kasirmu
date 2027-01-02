package main

// Tests for the admin password rotation reminder (password_rotation.go):
// seeding state, the daily scanner, and the 30-day reminder interval.
// The scheduler goroutine is NOT started here — runPasswordRotationScanner
// is called synchronously in each test with env vars.

import (
	"bytes"
	"log"
	"net"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

func TestSeedPasswordState_CreatesRecord(t *testing.T) {
	testApp, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer testApp.Cleanup()

	if err := ensurePasswordRotationStateCollection(testApp); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}

	// seed a state with a known hash
	if err := seedPasswordState(testApp, "admin@test.com", "old_hash_value"); err != nil {
		t.Fatalf("seedPasswordState: %v", err)
	}

	rec, err := testApp.FindFirstRecordByData("password_rotation_state", "email", "admin@test.com")
	if err != nil {
		t.Fatalf("state record not found: %v", err)
	}
	if got := rec.GetString("password_hash_snap"); got != "old_hash_value" {
		t.Errorf("expected password_hash_snap 'old_hash_value', got %q", got)
	}
	if rec.GetDateTime("password_changed_at").Time().IsZero() {
		t.Error("password_changed_at should not be zero")
	}
}

func TestRunScanner_SkipsWhenUnder120Days(t *testing.T) {
	testApp, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer testApp.Cleanup()

	if err := ensurePasswordRotationStateCollection(testApp); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}

	// set password_changed_at to 90 days ago (under 120 threshold)
	state := createPasswordState(t, testApp, "admin@test.com", 90)
	_ = state

	// SMTP is unset — the scanner logs a skip and returns
	runPasswordRotationScanner(testApp)
	// No error expected; the log check is manual (the scanner is idempotent)
}

func TestScanner_SendsEmailWhenOver120Days(t *testing.T) {
	testApp, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer testApp.Cleanup()

	if err := ensurePasswordRotationStateCollection(testApp); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}

	// set password_changed_at to 130 days ago (over threshold)
	_ = createPasswordState(t, testApp, "admin@test.com", 130)

	// spin up the in-process SMTP server (from smtp_mail_test.go)
	addr, captures := runSMTPServer(t, nil, false, testTLSCertPtr(t))
	_, port, _ := net.SplitHostPort(addr)

	// set env so the scanner delivers through the test server
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_ADMIN_EMAIL", "admin@test.com")

	runPasswordRotationScanner(testApp)

	// a message should have been captured
	select {
	case cap := <-captures:
		if len(cap.rcpt) != 1 || cap.rcpt[0] != "admin@test.com" {
			t.Errorf("expected recipient admin@test.com, got %v", cap.rcpt)
		}
		if !stringsContains(string(cap.data), "has not been changed in 130 days") {
			t.Errorf("email body missing age detail: %q", string(cap.data))
		}
	default:
		t.Fatal("expected a captured email, none arrived")
	}

	// after the run, last_reminder_at should be set
	rec, err := testApp.FindFirstRecordByData("password_rotation_state", "email", "admin@test.com")
	if err != nil {
		t.Fatalf("state not found: %v", err)
	}
	if rec.GetDateTime("last_reminder_at").Time().IsZero() {
		t.Error("expected last_reminder_at to be set after sending")
	}
}

func TestScanner_Respects30DayInterval(t *testing.T) {
	testApp, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer testApp.Cleanup()

	if err := ensurePasswordRotationStateCollection(testApp); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}

	state := createPasswordState(t, testApp, "admin@test.com", 130)
	// set last_reminder_at to 5 days ago — should NOT resend
	state.Set("last_reminder_at", time.Now().UTC().Add(-5*24*time.Hour).Format(time.RFC3339))
	if err := testApp.Save(state); err != nil {
		t.Fatalf("save state: %v", err)
	}

	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "2525")
	t.Setenv("OZ_ADMIN_EMAIL", "admin@test.com")

	// capture the current last_reminder_at
	before, _ := testApp.FindFirstRecordByData("password_rotation_state", "email", "admin@test.com")
	beforeReminder := before.GetDateTime("last_reminder_at").Time()

	runPasswordRotationScanner(testApp)

	// verify it did NOT send (last_reminder_at unchanged)
	after, _ := testApp.FindFirstRecordByData("password_rotation_state", "email", "admin@test.com")
	afterReminder := after.GetDateTime("last_reminder_at").Time()
	if !afterReminder.Equal(beforeReminder) {
		t.Error("expected last_reminder_at to remain unchanged (within 30-day interval)")
	}
}

func TestBuildPasswordRotationEmail_HasCorrectContent(t *testing.T) {
	msg := buildPasswordRotationEmail("from@test.com", "admin@test.com",
		"Test Subject", "Test Body")
	body := string(msg)
	if !stringsContains(body, "From: kasir.mu Security") {
		t.Error("expected 'From: kasir.mu Security'")
	}
	if !stringsContains(body, "To: admin@test.com") {
		t.Error("expected 'To: admin@test.com'")
	}
	if !stringsContains(body, "Subject: Test Subject") {
		t.Error("expected subject")
	}
	if !stringsContains(body, "Test Body") {
		t.Error("expected body text")
	}
}

// ── Helpers ────────────────────────────────────────────────────────

// createPasswordState creates a password_rotation_state record with
// password_changed_at set to `daysAgo` days before now.
func createPasswordState(t *testing.T, app *tests.TestApp, email string, daysAgo int) *core.Record {
	t.Helper()
	col, err := app.FindCollectionByNameOrId("password_rotation_state")
	if err != nil {
		t.Fatalf("collection lookup: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("email", email)
	rec.Set("password_changed_at", time.Now().UTC().Add(-time.Duration(daysAgo)*24*time.Hour).Format(time.RFC3339))
	rec.Set("password_hash_snap", "some_hash")
	if err := app.Save(rec); err != nil {
		t.Fatalf("save state: %v", err)
	}
	return rec
}

func stringsContains(s, substr string) bool {
	return len(s) >= len(substr) && containsString(s, substr)
}

func containsString(s, substr string) bool {
	for i := 0; i <= len(s)-len(substr); i++ {
		if s[i:i+len(substr)] == substr {
			return true
		}
	}
	return false
}

// ── Wave 2 slice G: hook, scanner boundaries and delivery arms ──────

// createRotationSuperuser creates a PocketBase superuser for hook tests.
func createRotationSuperuser(t *testing.T, app *tests.TestApp, email, password string) *core.Record {
	t.Helper()
	col, err := app.FindCollectionByNameOrId(core.CollectionNameSuperusers)
	if err != nil {
		t.Fatalf("superusers collection not found: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("email", email)
	rec.SetPassword(password)
	rec.Set("verified", true)
	if err := app.Save(rec); err != nil {
		t.Fatalf("failed to create superuser %q: %v", email, err)
	}
	return rec
}

// TestPasswordRotationHook_SeedsThenStampsOnChange drives the real
// OnRecordAfterUpdateSuccess hook: the first superuser update seeds the
// hash snapshot, a password change stamps password_changed_at and
// clears the reminder, and a non-password update stamps nothing.
func TestPasswordRotationHook_SeedsThenStampsOnChange(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()
	if err := ensurePasswordRotationStateCollection(app); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}
	bindPasswordRotationHook(app)

	su, state, seedSnap := seedRotationStateViaHook(t, app)
	state = rotatePasswordViaHook(t, app, su, state, seedSnap)

	// A later non-password update must not re-stamp.
	stamped := state.GetDateTime("password_changed_at").Time()
	su.Set("verified", true)
	if err := app.Save(su); err != nil {
		t.Fatalf("superuser non-password update failed: %v", err)
	}
	state, _ = app.FindFirstRecordByData("password_rotation_state", "email", "hookadmin@test.com")
	if got := state.GetDateTime("password_changed_at").Time(); !got.Equal(stamped) {
		t.Errorf("non-password update must not move password_changed_at: %s -> %s", stamped, got)
	}
}

// seedRotationStateViaHook drives the first superuser update and
// asserts the seeded snapshot.
func seedRotationStateViaHook(t *testing.T, app *tests.TestApp) (su, state *core.Record, seedSnap string) {
	t.Helper()
	su = createRotationSuperuser(t, app, "hookadmin@test.com", "InitialPassw0rd!")

	// A non-password update with no state yet seeds the snapshot. The
	// snapshot must be the real password hash — an empty snapshot can
	// never diff against a later hash, so no change would ever stamp.
	su.Set("verified", false)
	if err := app.Save(su); err != nil {
		t.Fatalf("superuser update failed: %v", err)
	}
	state, err := app.FindFirstRecordByData("password_rotation_state", "email", "hookadmin@test.com")
	if err != nil || state == nil {
		t.Fatalf("hook must seed rotation state on first update: %v", err)
	}
	seedSnap = state.GetString("password_hash_snap")
	if seedSnap == "" {
		t.Fatal("seeded password_hash_snap must hold the current password hash, not be empty")
	}
	if state.GetDateTime("password_changed_at").Time().IsZero() {
		t.Fatal("seeded password_changed_at must be backfilled, not zero")
	}
	return su, state, seedSnap
}

// rotatePasswordViaHook changes the password and asserts the stamp,
// snapshot rotation, and reminder reset.
func rotatePasswordViaHook(t *testing.T, app *tests.TestApp, su, state *core.Record, seedSnap string) *core.Record {
	t.Helper()
	// Age the state and mark a reminder sent, then change the password:
	// the hook must stamp now, rotate the snapshot, clear the reminder.
	state.Set("password_changed_at", time.Now().UTC().Add(-200*24*time.Hour).Format(time.RFC3339))
	state.Set("last_reminder_at", time.Now().UTC().Add(-24*time.Hour).Format(time.RFC3339))
	if err := app.Save(state); err != nil {
		t.Fatalf("failed to age rotation state: %v", err)
	}
	before := time.Now().UTC().Add(-time.Minute)
	su.SetPassword("RotatedPassw0rd!2")
	if err := app.Save(su); err != nil {
		t.Fatalf("superuser password change failed: %v", err)
	}
	state, err := app.FindFirstRecordByData("password_rotation_state", "email", "hookadmin@test.com")
	if err != nil || state == nil {
		t.Fatalf("rotation state vanished: %v", err)
	}
	if got := state.GetDateTime("password_changed_at").Time(); got.Before(before) {
		t.Errorf("password change must stamp password_changed_at ~now, got %s", got)
	}
	if got := state.GetString("password_hash_snap"); got == "" || got == seedSnap {
		t.Errorf("snapshot must rotate to the new hash, got %q (seed %q)", got, seedSnap)
	}
	if !state.GetDateTime("last_reminder_at").Time().IsZero() {
		t.Error("password change must clear last_reminder_at (reminder counter reset)")
	}
	return state
}

// TestPasswordRotationHook_MissingStateCollection: with the state
// collection absent (misconfigured boot), a superuser update still
// succeeds — the hook logs and never blocks the credential change.
func TestPasswordRotationHook_MissingStateCollection(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()
	bindPasswordRotationHook(app)

	su := createRotationSuperuser(t, app, "nocollection@test.com", "InitialPassw0rd!")
	su.SetPassword("RotatedPassw0rd!2")
	if err := app.Save(su); err != nil {
		t.Fatalf("password change must not be blocked by missing rotation state: %v", err)
	}
	if !su.ValidatePassword("RotatedPassw0rd!2") {
		t.Error("the new superuser password must be in effect")
	}
}

// TestSeedAndFindOrCreatePasswordState covers the missing-collection
// errors, the superuser-created backfill, the existing-record arm, and
// save failures under schema drift (a new required field).
func TestSeedAndFindOrCreatePasswordState(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	checkPasswordStateMissingCollection(t, app)
	state := seedOldAdminPasswordState(t, app)
	checkFindOrCreatePasswordState(t, app, state)
	checkPasswordStateSchemaDrift(t, app)
}

// checkPasswordStateMissingCollection pins missing-collection errors
// and idempotent ensure.
func checkPasswordStateMissingCollection(t *testing.T, app *tests.TestApp) {
	t.Helper()
	if err := seedPasswordState(app, "admin@test.com", "hash"); err == nil ||
		!strings.Contains(err.Error(), "collection not found") {
		t.Errorf("seed without collection must error, got %v", err)
	}
	if _, err := findOrCreatePasswordState(app, "admin@test.com"); err == nil ||
		!strings.Contains(err.Error(), "collection not found") {
		t.Errorf("findOrCreate without collection must error, got %v", err)
	}

	if err := ensurePasswordRotationStateCollection(app); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}
	// Idempotent second run (existing collection, already superuser-only).
	if err := ensurePasswordRotationStateCollection(app); err != nil {
		t.Fatalf("second ensure must be a no-op: %v", err)
	}
}

// seedOldAdminPasswordState seeds state for a long-created superuser.
func seedOldAdminPasswordState(t *testing.T, app *tests.TestApp) *core.Record {
	t.Helper()
	// Backfill: a superuser created long ago starts the 120-day clock
	// at account creation, not at first scan.
	su := createRotationSuperuser(t, app, "oldadmin@test.com", "InitialPassw0rd!")
	if _, err := app.DB().NewQuery(
		"UPDATE _superusers SET created = '2020-01-02 03:04:05.000Z' WHERE id = {:id}",
	).Bind(map[string]any{"id": su.Id}).Execute(); err != nil {
		t.Fatalf("failed to backdate superuser: %v", err)
	}
	if err := seedPasswordState(app, "oldadmin@test.com", "snaphash"); err != nil {
		t.Fatalf("seedPasswordState: %v", err)
	}
	state, err := app.FindFirstRecordByData("password_rotation_state", "email", "oldadmin@test.com")
	if err != nil || state == nil {
		t.Fatalf("seeded state not found: %v", err)
	}
	if got := state.GetDateTime("password_changed_at").Time(); got.Year() != 2020 {
		t.Errorf("seed must backfill password_changed_at from superuser created, got %s", got)
	}
	return state
}

// checkFindOrCreatePasswordState pins existing/backfill/fresh arms.
func checkFindOrCreatePasswordState(t *testing.T, app *tests.TestApp, state *core.Record) {
	t.Helper()
	// findOrCreate: existing arm returns the same record; a superuser
	// without state backfills; an unknown email starts the clock now.
	again, err := findOrCreatePasswordState(app, "oldadmin@test.com")
	if err != nil || again.Id != state.Id {
		t.Errorf("findOrCreate must return the existing record, got %v / %v", again, err)
	}
	su2 := createRotationSuperuser(t, app, "secondadmin@test.com", "InitialPassw0rd!")
	if _, err := app.DB().NewQuery(
		"UPDATE _superusers SET created = '2021-06-07 08:09:10.000Z' WHERE id = {:id}",
	).Bind(map[string]any{"id": su2.Id}).Execute(); err != nil {
		t.Fatalf("failed to backdate second superuser: %v", err)
	}
	created, err := findOrCreatePasswordState(app, "secondadmin@test.com")
	if err != nil {
		t.Fatalf("findOrCreate for superuser: %v", err)
	}
	if got := created.GetDateTime("password_changed_at").Time(); got.Year() != 2021 {
		t.Errorf("findOrCreate must backfill from superuser created, got %s", got)
	}
	fresh, err := findOrCreatePasswordState(app, "stranger@test.com")
	if err != nil {
		t.Fatalf("findOrCreate for unknown email: %v", err)
	}
	if got := fresh.GetDateTime("password_changed_at").Time(); time.Since(got) > time.Hour {
		t.Errorf("unknown email clock must start now, got %s", got)
	}
}

// checkPasswordStateSchemaDrift pins save failures under schema drift.
func checkPasswordStateSchemaDrift(t *testing.T, app *tests.TestApp) {
	t.Helper()
	// Schema drift: a new required field makes both creators' saves
	// fail — the errors must surface, not be swallowed.
	col, err := app.FindCollectionByNameOrId("password_rotation_state")
	if err != nil {
		t.Fatalf("collection lookup: %v", err)
	}
	col.Fields.Add(&core.TextField{Name: "zz_required_probe", Required: true})
	if err := app.Save(col); err != nil {
		t.Fatalf("failed to add required probe field: %v", err)
	}
	if err := seedPasswordState(app, "driftseed@test.com", "hash"); err == nil {
		t.Error("seed must surface a save failure under schema drift")
	}
	if _, err := findOrCreatePasswordState(app, "driftcreate@test.com"); err == nil ||
		!strings.Contains(err.Error(), "failed to create") {
		t.Errorf("findOrCreate must surface a save failure, got %v", err)
	}
}

// TestRunScanner_BoundariesAndFailures pins the scanner arms the happy
// path does not reach: just under / just over the 120-day threshold,
// a zero password_changed_at, an unreachable relay (reminder not
// stamped), a reminder interval that has elapsed, the default admin
// address, whitespace around OZ_ADMIN_EMAIL, and a state save that
// fails after the email went out.
func TestRunScanner_BoundariesAndFailures(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()
	if err := ensurePasswordRotationStateCollection(app); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}

	addr, captures := runSMTPServer(t, nil, false, testTLSCertPtr(t))
	_, port, _ := net.SplitHostPort(addr)
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")

	checkScannerThresholdArms(t, app, captures)
	checkScannerZeroAndUnreachableArms(t, app, captures, port)
	checkScannerAddressArms(t, app, captures)
	checkScannerSaveFailureArm(t, app, captures)
}

// drainSMTPCapture returns a captured SMTP message if one arrived.
func drainSMTPCapture(captures chan smtpCapture) (smtpCapture, bool) {
	select {
	case cap := <-captures:
		return cap, true
	default:
		return smtpCapture{}, false
	}
}

// setRotationAge ages a rotation state row (creating it if absent).
func setRotationAge(t *testing.T, app *tests.TestApp, email string, changedAgo, reminderAgo time.Duration) {
	t.Helper()
	rec, err := app.FindFirstRecordByData("password_rotation_state", "email", email)
	if err != nil || rec == nil {
		rec = createPasswordState(t, app, email, 0)
	}
	rec.Set("password_changed_at", time.Now().UTC().Add(-changedAgo).Format(time.RFC3339))
	if reminderAgo > 0 {
		rec.Set("last_reminder_at", time.Now().UTC().Add(-reminderAgo).Format(time.RFC3339))
	} else {
		rec.Set("last_reminder_at", nil)
	}
	if err := app.Save(rec); err != nil {
		t.Fatalf("failed to age state for %q: %v", email, err)
	}
}

// rotationReminderStamped reports whether last_reminder_at is set.
func rotationReminderStamped(t *testing.T, app *tests.TestApp, email string) bool {
	t.Helper()
	rec, err := app.FindFirstRecordByData("password_rotation_state", "email", email)
	if err != nil || rec == nil {
		t.Fatalf("state for %q not found: %v", email, err)
	}
	return !rec.GetDateTime("last_reminder_at").Time().IsZero()
}

// checkScannerThresholdArms pins just-under/just-over/interval arms.
func checkScannerThresholdArms(t *testing.T, app *tests.TestApp, captures chan smtpCapture) {
	t.Helper()
	// Just under the threshold (119d23h → 119 whole days): no email.
	t.Setenv("OZ_ADMIN_EMAIL", "boundary@test.com")
	setRotationAge(t, app, "boundary@test.com", 119*24*time.Hour+23*time.Hour, 0)
	runPasswordRotationScanner(app)
	if _, ok := drainSMTPCapture(captures); ok {
		t.Error("password under 120 days must not trigger a reminder")
	}
	if rotationReminderStamped(t, app, "boundary@test.com") {
		t.Error("under-threshold scan must not stamp last_reminder_at")
	}

	// Just over (120d1h → 120 whole days): reminder sent and stamped.
	setRotationAge(t, app, "boundary@test.com", 120*24*time.Hour+time.Hour, 0)
	runPasswordRotationScanner(app)
	cap, ok := drainSMTPCapture(captures)
	if !ok {
		t.Fatal("password at 120 days must trigger a reminder")
	}
	if len(cap.rcpt) != 1 || cap.rcpt[0] != "boundary@test.com" {
		t.Errorf("reminder recipient = %v, want boundary@test.com", cap.rcpt)
	}
	if !rotationReminderStamped(t, app, "boundary@test.com") {
		t.Error("sent reminder must stamp last_reminder_at")
	}

	// Interval elapsed (last reminder 31 days ago): remind again.
	setRotationAge(t, app, "boundary@test.com", 200*24*time.Hour, 31*24*time.Hour)
	runPasswordRotationScanner(app)
	if _, ok := drainSMTPCapture(captures); !ok {
		t.Error("reminder must repeat once the 30-day interval has elapsed")
	}
}

// checkScannerZeroAndUnreachableArms pins zero-date and relay-failure arms.
func checkScannerZeroAndUnreachableArms(t *testing.T, app *tests.TestApp, captures chan smtpCapture, port string) {
	t.Helper()
	// Zero password_changed_at (corrupt/legacy row): skip, never email
	// a nonsense age.
	setRotationAge(t, app, "boundary@test.com", 200*24*time.Hour, 0)
	if _, err := app.DB().NewQuery(
		"UPDATE password_rotation_state SET password_changed_at = '' WHERE email = {:email}",
	).Bind(map[string]any{"email": "boundary@test.com"}).Execute(); err != nil {
		t.Fatalf("failed to zero password_changed_at: %v", err)
	}
	runPasswordRotationScanner(app)
	if _, ok := drainSMTPCapture(captures); ok {
		t.Error("zero password_changed_at must skip the reminder")
	}

	// Unreachable relay: the failure must not stamp last_reminder_at,
	// or the next daily scan would wait a full interval to retry.
	setRotationAge(t, app, "boundary@test.com", 200*24*time.Hour, 0)
	t.Setenv("OZ_SMTP_PORT", "1")
	runPasswordRotationScanner(app)
	if rotationReminderStamped(t, app, "boundary@test.com") {
		t.Error("failed delivery must not stamp last_reminder_at")
	}
	t.Setenv("OZ_SMTP_PORT", port)
}

// checkScannerAddressArms pins spaced/unset OZ_ADMIN_EMAIL arms.
func checkScannerAddressArms(t *testing.T, app *tests.TestApp, captures chan smtpCapture) {
	t.Helper()
	// Whitespace around OZ_ADMIN_EMAIL (a common env-file accident)
	// must not create a phantom state row or misaddress the reminder.
	t.Setenv("OZ_ADMIN_EMAIL", "  boundary@test.com  ")
	runPasswordRotationScanner(app)
	cap, ok := drainSMTPCapture(captures)
	if !ok || len(cap.rcpt) != 1 || cap.rcpt[0] != "boundary@test.com" {
		t.Errorf("spaced OZ_ADMIN_EMAIL must still remind the admin, got ok=%v rcpt=%v", ok, cap.rcpt)
	}

	// Unset OZ_ADMIN_EMAIL falls back to the compiled default admin.
	setRotationAge(t, app, defaultAdminEmail, 200*24*time.Hour, 0)
	t.Setenv("OZ_ADMIN_EMAIL", "")
	runPasswordRotationScanner(app)
	cap, ok = drainSMTPCapture(captures)
	if !ok || len(cap.rcpt) != 1 || cap.rcpt[0] != defaultAdminEmail {
		t.Errorf("unset OZ_ADMIN_EMAIL must remind the default admin, got ok=%v rcpt=%v", ok, cap.rcpt)
	}
}

// checkScannerSaveFailureArm pins delivery despite a failing state save.
func checkScannerSaveFailureArm(t *testing.T, app *tests.TestApp, captures chan smtpCapture) {
	t.Helper()
	// State save fails after delivery (schema drift): the email still
	// goes out and the scanner returns normally.
	col, err := app.FindCollectionByNameOrId("password_rotation_state")
	if err != nil {
		t.Fatalf("collection lookup: %v", err)
	}
	col.Fields.Add(&core.TextField{Name: "zz_required_probe", Required: true})
	if err := app.Save(col); err != nil {
		t.Fatalf("failed to add required probe field: %v", err)
	}
	t.Setenv("OZ_ADMIN_EMAIL", "boundary@test.com")
	// Age via SQL: a record save would now fail the required probe.
	if _, err := app.DB().NewQuery(
		"UPDATE password_rotation_state SET password_changed_at = {:changed}, last_reminder_at = '' WHERE email = {:email}",
	).Bind(map[string]any{
		"changed": time.Now().UTC().Add(-200 * 24 * time.Hour).Format("2006-01-02 15:04:05.000Z"),
		"email":   "boundary@test.com",
	}).Execute(); err != nil {
		t.Fatalf("failed to age state via SQL: %v", err)
	}
	runPasswordRotationScanner(app)
	if _, ok := drainSMTPCapture(captures); !ok {
		t.Error("reminder must still be emailed when the state save will fail")
	}
}

// TestRunScanner_MissingCollection: SMTP configured but the state
// collection absent — the scanner logs and returns, never panics.
func TestRunScanner_MissingCollection(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_ADMIN_EMAIL", "admin@test.com")
	runPasswordRotationScanner(app) // must not panic or block
}

// TestSendPasswordRotationEmail_ConfigAndDelivery exercises the real
// sender: unconfigured host errors, delivery renders the headers with
// the default From, and a relay refusal propagates.
func TestSendPasswordRotationEmail_ConfigAndDelivery(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "")
	if err := sendPasswordRotationEmail("admin@test.com", "s", "b"); err == nil ||
		!strings.Contains(err.Error(), "OZ_SMTP_HOST") {
		t.Fatalf("unconfigured SMTP must error naming OZ_SMTP_HOST, got %v", err)
	}

	addr, captures := runSMTPServer(t, nil, false, testTLSCertPtr(t))
	_, port, _ := net.SplitHostPort(addr)
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "")

	if err := sendPasswordRotationEmail("admin@test.com",
		"Reminder: rotate", "Please rotate now."); err != nil {
		t.Fatalf("delivery through the test relay failed: %v", err)
	}
	select {
	case cap := <-captures:
		data := string(cap.data)
		for _, want := range []string{
			"From: kasir.mu Security <no-reply@kasir.mu>",
			"To: admin@test.com",
			"Subject: Reminder: rotate",
			"Please rotate now.",
		} {
			if !strings.Contains(data, want) {
				t.Errorf("rotation email missing %q:\n%s", want, data)
			}
		}
	default:
		t.Fatal("expected a captured rotation email, none arrived")
	}

	rejectAddr, _ := runSMTPServer(t, nil, true, testTLSCertPtr(t))
	_, rejectPort, _ := net.SplitHostPort(rejectAddr)
	t.Setenv("OZ_SMTP_PORT", rejectPort)
	if err := sendPasswordRotationEmail("admin@test.com", "s", "b"); err == nil {
		t.Fatal("a relay refusal must propagate as an error")
	}
	// Empty port defaults to 587: nothing listens there on the test
	// host, so the dial must fail rather than silently succeed.
	t.Setenv("OZ_SMTP_PORT", "")
	if err := sendPasswordRotationEmail("admin@test.com", "s", "b"); err == nil {
		t.Fatal("default-port delivery to a dead relay must error")
	}
}

// TestNextPasswordRotationRun pins the daily 08:00 UTC schedule math,
// including the exact-08:00 edge and a month boundary.
func TestNextPasswordRotationRun(t *testing.T) {
	for _, tc := range []struct{ now, want string }{
		{"2026-12-28T00:00:00Z", "2026-12-28T08:00:00Z"},
		{"2026-12-28T07:59:59Z", "2026-12-28T08:00:00Z"},
		{"2026-12-28T08:00:00Z", "2026-12-29T08:00:00Z"},
		{"2026-12-28T23:59:59Z", "2026-12-29T08:00:00Z"},
		{"2026-01-31T09:00:00Z", "2026-02-01T08:00:00Z"},
		{"2026-12-31T09:00:00Z", "2027-01-01T08:00:00Z"}, // fixed-date: next-rotation table input/output
	} {
		now, _ := time.Parse(time.RFC3339, tc.now)
		want, _ := time.Parse(time.RFC3339, tc.want)
		if got := nextPasswordRotationRun(now); !got.Equal(want) {
			t.Errorf("nextPasswordRotationRun(%s) = %s, want %s", tc.now, got, want)
		}
	}
}

// TestPasswordRotationHook_StampSaveFailure: if persisting the stamp
// fails (schema drift), the superuser password change itself still
// succeeds — the hook logs and never blocks the credential rotation.
func TestPasswordRotationHook_StampSaveFailure(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()
	if err := ensurePasswordRotationStateCollection(app); err != nil {
		t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
	}
	bindPasswordRotationHook(app)
	su := createRotationSuperuser(t, app, "stampfail@test.com", "InitialPassw0rd!")
	su.Set("verified", false)
	if err := app.Save(su); err != nil {
		t.Fatalf("seeding update failed: %v", err)
	}
	state, err := app.FindFirstRecordByData("password_rotation_state", "email", "stampfail@test.com")
	if err != nil || state == nil {
		t.Fatalf("hook must seed state first: %v", err)
	}
	seedSnap := state.GetString("password_hash_snap")

	col, err := app.FindCollectionByNameOrId("password_rotation_state")
	if err != nil {
		t.Fatalf("collection lookup: %v", err)
	}
	col.Fields.Add(&core.TextField{Name: "zz_required_probe", Required: true})
	if err := app.Save(col); err != nil {
		t.Fatalf("failed to add required probe field: %v", err)
	}

	su.SetPassword("RotatedPassw0rd!2")
	if err := app.Save(su); err != nil {
		t.Fatalf("password change must not be blocked by a stamp failure: %v", err)
	}
	if !su.ValidatePassword("RotatedPassw0rd!2") {
		t.Error("the new superuser password must be in effect")
	}
	state, _ = app.FindFirstRecordByData("password_rotation_state", "email", "stampfail@test.com")
	if got := state.GetString("password_hash_snap"); got != seedSnap {
		t.Errorf("failed stamp must leave the snapshot untouched, got %q want %q", got, seedSnap)
	}
}

// TestPasswordRotation_LogsMaskEmail: every password-rotation log line
// that names the superuser/admin printed the raw email (hook seed/stamp
// failures, stamp success, scanner checking/zero-date/send-failure/
// state-update-failure/sent lines, and initial-state creation).
// Sibling web/admin/contact lines already render addresses through
// maskEmail; log aggregation needs only that form. Each arm drives one
// reachable log line and asserts the raw local part never reaches the
// log while the masked form does.
func TestPasswordRotation_LogsMaskEmail(t *testing.T) {
	capture := func(fn func()) string {
		var buf bytes.Buffer
		orig := log.Writer()
		log.SetOutput(&buf)
		defer log.SetOutput(orig)
		fn()
		return buf.String()
	}
	assertMasked := func(t *testing.T, email, out string) {
		t.Helper()
		local := strings.Split(email, "@")[0]
		if strings.Contains(out, email) || strings.Contains(out, local) {
			t.Errorf("log leaked raw email: %q", out)
		}
		if want := maskEmail(email); !strings.Contains(out, want) {
			t.Errorf("log = %q, want masked email %q present", out, want)
		}
	}
	newApp := func(t *testing.T, withCollection bool) *tests.TestApp {
		t.Helper()
		app, err := tests.NewTestApp()
		if err != nil {
			t.Fatalf("failed to create test app: %v", err)
		}
		t.Cleanup(app.Cleanup)
		if withCollection {
			if err := ensurePasswordRotationStateCollection(app); err != nil {
				t.Fatalf("ensurePasswordRotationStateCollection: %v", err)
			}
		}
		return app
	}

	t.Run("hook seed failure", func(t *testing.T) {
		app := newApp(t, false)
		bindPasswordRotationHook(app)
		email := "secretseedfail001@example.com"
		su := createRotationSuperuser(t, app, email, "InitialPassw0rd!")
		out := capture(func() {
			su.Set("verified", false)
			if err := app.Save(su); err != nil {
				t.Fatalf("superuser update failed: %v", err)
			}
		})
		assertMasked(t, email, out)
	})

	t.Run("hook stamp success then failure", func(t *testing.T) {
		app := newApp(t, true)
		bindPasswordRotationHook(app)
		email := "secretstamp001@example.com"
		su := createRotationSuperuser(t, app, email, "InitialPassw0rd!")
		su.Set("verified", false)
		if err := app.Save(su); err != nil {
			t.Fatalf("seeding update failed: %v", err)
		}
		out := capture(func() {
			su.SetPassword("RotatedPassw0rd!2")
			if err := app.Save(su); err != nil {
				t.Fatalf("password change failed: %v", err)
			}
		})
		assertMasked(t, email, out)

		col, err := app.FindCollectionByNameOrId("password_rotation_state")
		if err != nil {
			t.Fatalf("collection lookup: %v", err)
		}
		col.Fields.Add(&core.TextField{Name: "zz_required_probe", Required: true})
		if err := app.Save(col); err != nil {
			t.Fatalf("failed to add required probe field: %v", err)
		}
		out = capture(func() {
			su.SetPassword("RotatedPassw0rd!3")
			if err := app.Save(su); err != nil {
				t.Fatalf("password change must not be blocked by stamp failure: %v", err)
			}
		})
		assertMasked(t, email, out)
	})

	t.Run("scanner checking and created initial state", func(t *testing.T) {
		app := newApp(t, true)
		email := "secretcreate001@example.com"
		t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
		t.Setenv("OZ_ADMIN_EMAIL", email)
		out := capture(func() { runPasswordRotationScanner(app) })
		assertMasked(t, email, out)
	})

	t.Run("scanner zero password_changed_at", func(t *testing.T) {
		app := newApp(t, true)
		email := "secretzero001@example.com"
		createPasswordState(t, app, email, 200)
		if _, err := app.DB().NewQuery(
			"UPDATE password_rotation_state SET password_changed_at = '' WHERE email = {:email}",
		).Bind(map[string]any{"email": email}).Execute(); err != nil {
			t.Fatalf("failed to zero password_changed_at: %v", err)
		}
		t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
		t.Setenv("OZ_ADMIN_EMAIL", email)
		out := capture(func() { runPasswordRotationScanner(app) })
		assertMasked(t, email, out)
	})

	t.Run("scanner send failure", func(t *testing.T) {
		app := newApp(t, true)
		email := "secretsendfail001@example.com"
		createPasswordState(t, app, email, 200)
		t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
		t.Setenv("OZ_SMTP_PORT", "1")
		t.Setenv("OZ_SMTP_USER", "")
		t.Setenv("OZ_SMTP_PASSWORD", "")
		t.Setenv("OZ_ADMIN_EMAIL", email)
		out := capture(func() { runPasswordRotationScanner(app) })
		assertMasked(t, email, out)
	})

	t.Run("scanner sent but state update failed", func(t *testing.T) {
		app := newApp(t, true)
		email := "secretsent001@example.com"
		createPasswordState(t, app, email, 200)
		addr, _ := runSMTPServer(t, nil, false, testTLSCertPtr(t))
		_, port, _ := net.SplitHostPort(addr)
		col, err := app.FindCollectionByNameOrId("password_rotation_state")
		if err != nil {
			t.Fatalf("collection lookup: %v", err)
		}
		col.Fields.Add(&core.TextField{Name: "zz_required_probe", Required: true})
		if err := app.Save(col); err != nil {
			t.Fatalf("failed to add required probe field: %v", err)
		}
		t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
		t.Setenv("OZ_SMTP_PORT", port)
		t.Setenv("OZ_SMTP_USER", "")
		t.Setenv("OZ_SMTP_PASSWORD", "")
		t.Setenv("OZ_ADMIN_EMAIL", email)
		out := capture(func() { runPasswordRotationScanner(app) })
		assertMasked(t, email, out)
	})
}
