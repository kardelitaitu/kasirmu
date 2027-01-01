package main

// Coverage slice E (activate.go): the machine-seat conflict refusals on
// both activation paths, legacy JSON-array relation owners, the
// trial-lock fail-closed arm, the missing-tenants misconfiguration arm,
// the rotation-notice default SMTP port, and the machine_id field
// registerMachine must persist for the CRL/dashboard readers.

import (
	"errors"
	"net/http"
	"strings"
	"testing"
)

// TestActivate_MachineLimitConflictRefusesNewMachine: at the free tier's
// single seat, a NEW machine is refused 409 on first activation and on
// re-activation alike — the key stays unconsumed, no subscription is
// minted, the extra machine is not registered, and no api_key rotation
// is reached on the re-activation path.
func TestActivate_MachineLimitConflictRefusesNewMachine(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	// First activation: existing tenant, unused free key, seat taken.
	seedTenant(t, app, "activlimit00001", "activlimitkey01", "active")
	if _, err := registerMachine(app, "aaaaaaaaaaaaaaa", "activlimit00001", false); err != nil {
		t.Fatalf("seed existing machine: %v", err)
	}
	seedLicenseKey(t, app, "OZ-LIMIT-FREE01", "free", "unused", "2099-12-31 23:59:59.000Z")

	rec := servePost(t, se, "/api/v1/license/activate", "Bearer activlimitkey01", nil,
		`{"key":"OZ-LIMIT-FREE01","email":"activlimit00001@example.com","machine_id":"bbbbbbbbbbbbbbb"}`)
	if rec.Code != http.StatusConflict ||
		!strings.Contains(rec.Body.String(), "machine limit reached (1 machines allowed on free tier)") {
		t.Fatalf("first activation over the seat limit: expected 409, got %d: %s", rec.Code, rec.Body.String())
	}
	key, _ := app.FindFirstRecordByData("license_keys", "key", "OZ-LIMIT-FREE01")
	if key.GetString("status") != "unused" {
		t.Errorf("a seat-refused activation must not consume the key, status = %q", key.GetString("status"))
	}
	if subs, _ := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 0, 0,
		map[string]any{"tid": "activlimit00001"}); len(subs) != 0 {
		t.Errorf("a seat-refused activation must not mint a subscription, got %d", len(subs))
	}
	if _, err := app.FindRecordById("tenant_machines", "bbbbbbbbbbbbbbb"); err == nil {
		t.Error("a seat-refused machine must not be registered")
	}

	// Re-activation: activated key + active free subscription, seat
	// taken, new machine, and a recovery code in hand — the 409 must
	// land before registration or any api_key rotation.
	seedTenant(t, app, "activlimit00002", "activlimitkey02", "active")
	seedSubscription(t, app, "activlimit00002", "free", "active")
	seedActivatedLicenseKey(t, app, "OZ-LIMIT-REACT1", "free", "activated",
		"2099-12-31 23:59:59.000Z", "activlimit00002")
	if _, err := registerMachine(app, "ccccccccccccccc", "activlimit00002", false); err != nil {
		t.Fatalf("seed existing machine: %v", err)
	}
	tenantBefore, _ := app.FindRecordById("tenants", "activlimit00002")
	hashBefore := tenantBefore.GetString("api_key")
	webOtpStore.storeCode("activlimit00002@example.com", hashOtpCode("123456"))

	rec = servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-LIMIT-REACT1","email":"activlimit00002@example.com","machine_id":"ddddddddddddddd","recovery_code":"123456"}`)
	if rec.Code != http.StatusConflict ||
		!strings.Contains(rec.Body.String(), "machine limit reached") {
		t.Fatalf("re-activation over the seat limit: expected 409, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Error("a seat-refused re-activation must not return the subscription")
	}
	tenantAfter, _ := app.FindRecordById("tenants", "activlimit00002")
	if tenantAfter.GetString("api_key") != hashBefore {
		t.Error("a seat-refused re-activation must not rotate the api_key")
	}
	webOtpStore.mu.Lock()
	_, codeStored := webOtpStore.codes[otpCodeKey(purposeLogin, "activlimit00002@example.com")]
	webOtpStore.mu.Unlock()
	if !codeStored {
		t.Error("a seat-refused re-activation must not consume the recovery code")
	}
	if _, err := app.FindRecordById("tenant_machines", "ddddddddddddddd"); err == nil {
		t.Error("a seat-refused machine must not be registered on re-activation")
	}
}

// TestActivate_LegacyJSONArrayOwnersRecognized: relation columns written
// by older builds hold a JSON array ('["<id>"]') instead of the bare id.
// Both owner resolutions — the trial lock's tenant_id and the key's
// activated_by — must still recognise the owner: a different tenant is
// denied the trial, the owner is allowed, and the owner's re-activation
// returns the existing subscription instead of a spurious 401.
func TestActivate_LegacyJSONArrayOwnersRecognized(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "legacyown000001", "legacyownkey001", "active")
	seedTenant(t, app, "legacyown000002", "legacyownkey002", "active")

	seedTrialRegistration(t, app, trialFP1, "legacyown000001")
	if _, err := app.DB().NewQuery(
		"UPDATE trial_registrations SET tenant_id = {:v} WHERE hardware_fingerprint = {:fp}",
	).Bind(map[string]any{"v": `["legacyown000001"]`, "fp": trialFP1}).Execute(); err != nil {
		t.Fatalf("rewrite trial owner as legacy JSON array: %v", err)
	}
	err := enforceTrialLock(app, trialFP1, "", "legacyown000002", 14)
	var denied *trialLockDenied
	if !errors.As(err, &denied) || denied.code != "TRIAL_ALREADY_CLAIMED" {
		t.Errorf("legacy-array trial owner, different tenant: err = %v, want TRIAL_ALREADY_CLAIMED denial", err)
	}
	if err := enforceTrialLock(app, trialFP1, "", "legacyown000001", 14); err != nil {
		t.Errorf("legacy-array trial owner, same tenant re-install: err = %v, want allow", err)
	}

	seedSubscription(t, app, "legacyown000001", "pro", "active")
	seedActivatedLicenseKey(t, app, "OZ-LEGACY-OWN01", "pro", "activated",
		"2099-12-31 23:59:59.000Z", "legacyown000001")
	if _, err := app.DB().NewQuery(
		"UPDATE license_keys SET activated_by = {:v} WHERE key = {:k}",
	).Bind(map[string]any{"v": `["legacyown000001"]`, "k": "OZ-LEGACY-OWN01"}).Execute(); err != nil {
		t.Fatalf("rewrite activated_by as legacy JSON array: %v", err)
	}
	rec := servePost(t, se, "/api/v1/license/activate", "Bearer legacyownkey001", nil,
		`{"key":"OZ-LEGACY-OWN01","email":"legacyown000001@example.com","machine_id":"eeeeeeeeeeeeeee"}`)
	if rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), "signed_payload") {
		t.Fatalf("legacy-array activated_by re-activation: expected 200 with the subscription, got %d: %s",
			rec.Code, rec.Body.String())
	}
}

// TestActivate_TrialLockStoreMissingFailsClosed: when the
// trial_registrations collection is gone, a trial activation must fail
// closed (500, key unconsumed, no subscription) rather than minting a
// trial the one-per-device lock never vetted.
func TestActivate_TrialLockStoreMissingFailsClosed(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "triallockmiss01", "triallockkey001", "active")
	seedTrialKey(t, app, "OZ-TRIAL-MISS01", "plus", "unused", "2099-12-31 23:59:59.000Z")

	coll, err := app.FindCollectionByNameOrId("trial_registrations")
	if err != nil {
		t.Fatalf("trial_registrations collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("delete trial_registrations collection: %v", err)
	}

	rec := servePost(t, se, "/api/v1/license/activate", "Bearer triallockkey001", nil,
		`{"key":"OZ-TRIAL-MISS01","email":"triallockmiss01@example.com","machine_id":"`+trialFP1+`","hardware_fingerprint":"`+trialFP1+`"}`)
	if rec.Code != http.StatusInternalServerError ||
		!strings.Contains(rec.Body.String(), "failed to verify trial eligibility") {
		t.Fatalf("trial activation without the lock store: expected 500 fail-closed, got %d: %s",
			rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signed_payload") {
		t.Error("a fail-closed trial activation must not return a subscription")
	}
	key, _ := app.FindFirstRecordByData("license_keys", "key", "OZ-TRIAL-MISS01")
	if key.GetString("status") != "unused" {
		t.Errorf("a fail-closed trial activation must not consume the key, status = %q", key.GetString("status"))
	}
	if subs, _ := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 0, 0,
		map[string]any{"tid": "triallockmiss01"}); len(subs) != 0 {
		t.Errorf("a fail-closed trial activation must not mint a subscription, got %d", len(subs))
	}
}

// TestActivate_MissingTenantsCollectionRefusesNewTenant: a fresh-email
// activation on a server whose tenants collection is missing answers
// the generic misconfiguration 500 and leaves the key unused.
func TestActivate_MissingTenantsCollectionRefusesNewTenant(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectAppWithoutCollection(t, map[string]bool{"tenants": true})
	defer app.Cleanup()
	seedLicenseKey(t, app, "OZ-NOTENANTS001", "pro", "unused", "2099-12-31 23:59:59.000Z")

	rec := servePost(t, se, "/api/v1/license/activate", "", nil,
		`{"key":"OZ-NOTENANTS001","email":"newtenant@example.com","machine_id":"fffffffffffffff"}`)
	if rec.Code != http.StatusInternalServerError ||
		!strings.Contains(rec.Body.String(), "tenants collection not found") {
		t.Fatalf("missing tenants collection: expected misconfiguration 500, got %d: %s",
			rec.Code, rec.Body.String())
	}
	key, _ := app.FindFirstRecordByData("license_keys", "key", "OZ-NOTENANTS001")
	if key.GetString("status") != "unused" {
		t.Errorf("a misconfiguration refusal must not consume the key, status = %q", key.GetString("status"))
	}
}

// TestRegisterMachine_PersistsMachineIDField: the CRL and the device
// dashboards read the machine_id FIELD, so registration must persist it
// alongside the record id — and heal legacy rows that only carry the id
// when the device re-activates. A legacy non-hex id (outside the
// field's ^[a-f0-9]{15}$ pattern) must still register, with the field
// left empty rather than failing the save.
func TestRegisterMachine_PersistsMachineIDField(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "machinefield001", "machinefieldkey", "active")

	if conflict, err := registerMachine(app, trialFP1, "machinefield001", true); conflict || err != nil {
		t.Fatalf("registerMachine = (%v, %v), want clean registration", conflict, err)
	}
	rec, err := app.FindRecordById("tenant_machines", trialFP1)
	if err != nil {
		t.Fatalf("registered machine not found: %v", err)
	}
	if got := rec.GetString("machine_id"); got != trialFP1 {
		t.Errorf("machine_id field = %q, want %q (CRL/dashboard readers key on the field)", got, trialFP1)
	}

	// Legacy row: id only, field empty — re-registration heals it.
	if _, err := app.DB().NewQuery(
		"UPDATE tenant_machines SET machine_id = '' WHERE id = {:id}",
	).Bind(map[string]any{"id": trialFP1}).Execute(); err != nil {
		t.Fatalf("blank machine_id field: %v", err)
	}
	if conflict, err := registerMachine(app, trialFP1, "machinefield001", true); conflict || err != nil {
		t.Fatalf("re-registerMachine = (%v, %v), want clean registration", conflict, err)
	}
	rec, _ = app.FindRecordById("tenant_machines", trialFP1)
	if got := rec.GetString("machine_id"); got != trialFP1 {
		t.Errorf("machine_id field after re-registration = %q, want healed %q", got, trialFP1)
	}

	// Non-hex legacy id: registers, field stays empty (pattern guard).
	if conflict, err := registerMachine(app, "legacydev000001", "machinefield001", true); conflict || err != nil {
		t.Fatalf("registerMachine legacy id = (%v, %v), want clean registration", conflict, err)
	}
	rec, err = app.FindRecordById("tenant_machines", "legacydev000001")
	if err != nil {
		t.Fatalf("legacy machine not found: %v", err)
	}
	if got := rec.GetString("machine_id"); got != "" {
		t.Errorf("machine_id field for a non-hex legacy id = %q, want empty", got)
	}
}

// TestSendAPIKeyRotationNoticeSMTP_DefaultPortRefusesDeadRelay: a blank
// OZ_SMTP_PORT falls back to 587, so a dead relay errors naming that
// port instead of silently succeeding or dialing a nonsense address.
func TestSendAPIKeyRotationNoticeSMTP_DefaultPortRefusesDeadRelay(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "  ")
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "")
	err := sendAPIKeyRotationNoticeSMTP("owner@example.com")
	if err == nil || !strings.Contains(err.Error(), "587") {
		t.Fatalf("blank port must default to 587 and fail against a dead relay, got %v", err)
	}
}
