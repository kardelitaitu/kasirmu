package main

// Tenant-create race on the activation door — the residual twin of the
// webhook upsert race (tenant_create_race_test.go).
//
// handleActivate is check-then-insert on the new-tenant branch and holds
// only the per-KEY lock there: two concurrent first activations for the
// same new email under DIFFERENT keys (or an activation racing a webhook
// tenant-create / self-signup for that email) both miss the email lookup,
// both mint an api_key, and the production unique index on
// tenants(email) rejects the loser's Save. The loser answered 500
// "failed to create tenant" even though the tenant now exists — a paid
// activation failing on a race it can simply adopt. (The loser's minted
// api_key was never returned on that error path; the fix must keep it
// that way — the plaintext it minted is stored nowhere.)
//
// The loser must instead adopt the race winner and run the SAME
// existing-tenant gates a sequential request would: webhook-issued keys
// mint-and-return a stored api_key, manual keys still require the
// tenant api_key (no race-shaped bypass of the H1 gate), and a Save
// failure with no winner row stays an honest 500.

import (
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

// attachTenantEmailUniqueIndex mirrors the production idx_tenants_email
// the Go-built fixture omits; without it the loser would mint a
// duplicate tenant instead of erroring, and there would be no race.
func attachTenantEmailUniqueIndex(t *testing.T, app core.App) {
	t.Helper()
	col, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection not found: %v", err)
	}
	col.Indexes = append(col.Indexes, "CREATE UNIQUE INDEX idx_tenants_email ON tenants (email)")
	if err := app.Save(col); err != nil {
		t.Fatalf("failed to attach the production email index: %v", err)
	}
}

// activateDirect invokes handleActivate against app (possibly a race
// wrapper) without the router, returning the recorder.
func activateDirect(app core.App, body string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(http.MethodPost, "/api/v1/license/activate", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	e := &core.RequestEvent{App: app}
	e.Request = req
	e.Response = rec
	_ = handleActivate(app)(e)
	return rec
}

func countTenantsForEmail(t *testing.T, app core.App, email string) int {
	t.Helper()
	rows, err := app.FindRecordsByFilter("tenants", "email = {:email}", "", 0, 0,
		map[string]any{"email": email})
	if err != nil {
		t.Fatalf("count tenants: %v", err)
	}
	return len(rows)
}

// A webhook-issued key losing the tenant-create race adopts the winner:
// activation succeeds against the winner tenant, and the api_key in the
// response is the one minted-and-stored by the existing-tenant flow —
// verifiable against the winner's stored hash, never the loser's
// unstored mint.
func TestActivate_TenantCreateRaceWebhookKeyAdoptsWinner(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	attachTenantEmailUniqueIndex(t, app)

	const email = "activate-race-webhook@example.com"
	const key = "OZ-ACT-RACE-WH01"
	seedLicenseKey(t, app, key, "pro", "unused", "2099-12-31 23:59:59.000Z")
	keyRec, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("seeded key not found: %v", err)
	}
	keyRec.Set("paddle_sub_id", "sub_act_race_01")
	if err := app.Save(keyRec); err != nil {
		t.Fatalf("mark key webhook-issued: %v", err)
	}

	race := &tenantCreateRaceApp{App: app, email: email}
	rec := activateDirect(race, `{"key":"`+key+`","email":"`+email+`","machine_id":"actracewhmach01"}`)
	if !race.raced || race.winnerID == "" {
		t.Fatal("race interleaving was not replayed")
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("race loser must adopt the winner and activate, got %d: %s", rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("parse response: %v", err)
	}
	if resp["tenant_id"] != race.winnerID {
		t.Errorf("tenant_id = %v, want race winner %s", resp["tenant_id"], race.winnerID)
	}
	returnedKey, _ := resp["api_key"].(string)
	if returnedKey == "" {
		t.Fatal("webhook-key activation must return the minted api_key")
	}
	winner, err := app.FindRecordById("tenants", race.winnerID)
	if err != nil {
		t.Fatalf("winner tenant not found: %v", err)
	}
	if !verifyAPIKey(winner.GetString("api_key"), returnedKey) {
		t.Error("returned api_key does not verify against the winner's stored hash — an unstored key was returned")
	}
	if n := countTenantsForEmail(t, app, email); n != 1 {
		t.Errorf("tenants for %s = %d, want exactly 1", email, n)
	}
	storedKey, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("license key not found: %v", err)
	}
	if storedKey.GetString("status") != "activated" || storedKey.GetString("activated_by") != race.winnerID {
		t.Errorf("key status/activated_by = %q/%q, want activated/%s",
			storedKey.GetString("status"), storedKey.GetString("activated_by"), race.winnerID)
	}
}

// A manual key losing the race runs the existing-tenant gate unchanged:
// without the tenant api_key it is refused 401 (not a 500, and not a
// race-shaped bypass), the key stays unused for a retry once the caller
// holds the winner's api_key, and no api_key is emitted.
func TestActivate_TenantCreateRaceManualKeyHitsExistingTenantGate(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	attachTenantEmailUniqueIndex(t, app)

	const email = "activate-race-manual@example.com"
	const key = "OZ-ACT-RACE-MAN1"
	seedLicenseKey(t, app, key, "pro", "unused", "2099-12-31 23:59:59.000Z")

	race := &tenantCreateRaceApp{App: app, email: email}
	rec := activateDirect(race, `{"key":"`+key+`","email":"`+email+`","machine_id":"actracemanmach1"}`)
	if !race.raced || race.winnerID == "" {
		t.Fatal("race interleaving was not replayed")
	}
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("manual-key race loser must hit the existing-tenant api_key gate (401), got %d: %s",
			rec.Code, rec.Body.String())
	}
	var resp map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
		t.Fatalf("parse response: %v", err)
	}
	if _, leaked := resp["api_key"]; leaked {
		t.Error("refused race loser must not receive an api_key")
	}
	if n := countTenantsForEmail(t, app, email); n != 1 {
		t.Errorf("tenants for %s = %d, want exactly 1", email, n)
	}
	storedKey, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("license key not found: %v", err)
	}
	if storedKey.GetString("status") != "unused" {
		t.Errorf("key status = %q, want unused (retryable once the caller holds the api_key)",
			storedKey.GetString("status"))
	}
	subs, err := app.FindRecordsByFilter("subscriptions", "tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": race.winnerID})
	if err != nil {
		t.Fatalf("count subscriptions: %v", err)
	}
	if len(subs) != 0 {
		t.Errorf("subscriptions for winner = %d, want 0 on a refused activation", len(subs))
	}
}

// tenantSaveFaultApp fails every tenants Save, replaying a storage /
// validation failure with NO race winner to adopt.
type tenantSaveFaultApp struct {
	core.App
}

func (a *tenantSaveFaultApp) Save(model core.Model) error {
	if rec, ok := model.(*core.Record); ok && rec != nil && rec.Collection() != nil &&
		rec.Collection().Name == "tenants" {
		return errors.New("injected tenant save failure")
	}
	return a.App.Save(model)
}

// A tenant Save failure with no winner row stays an honest 500 and
// consumes nothing — adoption must not paper over real failures.
func TestActivate_TenantSaveFailureWithoutWinnerStaysError(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	const email = "activate-save-fault@example.com"
	const key = "OZ-ACT-SAVEFLT01"
	seedLicenseKey(t, app, key, "pro", "unused", "2099-12-31 23:59:59.000Z")

	rec := activateDirect(&tenantSaveFaultApp{App: app},
		`{"key":"`+key+`","email":"`+email+`","machine_id":"actsavefltmach1"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("no-winner Save failure must stay 500, got %d: %s", rec.Code, rec.Body.String())
	}
	if n := countTenantsForEmail(t, app, email); n != 0 {
		t.Errorf("tenants for %s = %d, want 0", email, n)
	}
	storedKey, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("license key not found: %v", err)
	}
	if storedKey.GetString("status") != "unused" {
		t.Errorf("key status = %q, want unused", storedKey.GetString("status"))
	}
}
