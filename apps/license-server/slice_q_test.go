package main

// Slice Q coverage + refusal tests for the files no other wave-3 slice
// owns: pairing.go, release_pins.go, status.go, pause.go,
// revenue_events.go, revenue_adjustments.go, provider_revenue.go,
// quota_effect.go, env_url.go, sync_terminals.go, mask.go and
// server_hardening.go. The uncovered clusters in these files are almost
// all refusal / fault paths: malformed bodies, rate-limit and capacity
// refusals, and database failures that must surface as an honest 500 (or
// an honest degraded answer) rather than a false success. Each test
// asserts the observable contract — status, body vocabulary, and that
// nothing was written — not merely that a branch executed.

import (
	"crypto/rsa"
	"encoding/json"
	"errors"
	"io"
	"math/big"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/dbx"
	"github.com/pocketbase/pocketbase/core"
)

// sliceQFaultApp wraps a real test app and injects one named failure:
// a first-row lookup, a filter query, a collection lookup, or a save.
// Everything else delegates, so the handler runs against real data and
// the test can assert that a fault wrote nothing.
type sliceQFaultApp struct {
	core.App
	failData       string // FindFirstRecordByData collection
	failFilter     string // FindRecordsByFilter / FindFirstRecordByFilter collection
	failCollection string // FindCollectionByNameOrId name
	failSave       string // Save collection
	// failMachineTenant fails only the tenant_machines query for one
	// tenant, so a detector's continue-on-error can be told apart from
	// abort-on-error by a second tenant that still reports.
	failMachineTenant string
	// filterRecords returns canned rows for a collection's filter query
	// (for rows the schema will not let a test seed, e.g. an orphan
	// subscription with no tenant).
	filterRecords map[string][]*core.Record
	// filterErrRecord is returned together with an error from
	// FindFirstRecordByFilter for filterErrCollection: the shape
	// loadReleaseChannel must read as a genuine query failure rather
	// than "channel absent".
	filterErrCollection string
	filterErrRecord     *core.Record
}

var errSliceQFault = errors.New("slice Q injected fault")

func sliceQCollectionName(target any) string {
	switch v := target.(type) {
	case string:
		return v
	case *core.Record:
		if v != nil && v.Collection() != nil {
			return v.Collection().Name
		}
	}
	return ""
}

func (a *sliceQFaultApp) FindFirstRecordByData(
	collectionModelOrIdentifier any, key string, value any,
) (*core.Record, error) {
	if a.failData != "" && sliceQCollectionName(collectionModelOrIdentifier) == a.failData {
		return nil, errSliceQFault
	}
	return a.App.FindFirstRecordByData(collectionModelOrIdentifier, key, value)
}

func (a *sliceQFaultApp) FindRecordsByFilter(
	collectionModelOrIdentifier any,
	filter string,
	sort string,
	limit int,
	offset int,
	params ...dbx.Params,
) ([]*core.Record, error) {
	name := sliceQCollectionName(collectionModelOrIdentifier)
	if rows, ok := a.filterRecords[name]; ok {
		return rows, nil
	}
	if a.failFilter != "" && name == a.failFilter {
		return nil, errSliceQFault
	}
	if a.failMachineTenant != "" && name == "tenant_machines" &&
		len(params) > 0 && params[0]["tid"] == a.failMachineTenant {
		return nil, errSliceQFault
	}
	return a.App.FindRecordsByFilter(collectionModelOrIdentifier, filter, sort, limit, offset, params...)
}

func (a *sliceQFaultApp) FindFirstRecordByFilter(
	collectionModelOrIdentifier any,
	filter string,
	params ...dbx.Params,
) (*core.Record, error) {
	name := sliceQCollectionName(collectionModelOrIdentifier)
	if a.filterErrCollection != "" && name == a.filterErrCollection {
		return a.filterErrRecord, errSliceQFault
	}
	if a.failFilter != "" && name == a.failFilter {
		return nil, errSliceQFault
	}
	return a.App.FindFirstRecordByFilter(collectionModelOrIdentifier, filter, params...)
}

func (a *sliceQFaultApp) FindCollectionByNameOrId(nameOrId string) (*core.Collection, error) {
	if a.failCollection != "" && nameOrId == a.failCollection {
		return nil, errSliceQFault
	}
	return a.App.FindCollectionByNameOrId(nameOrId)
}

func (a *sliceQFaultApp) Save(model core.Model) error {
	if a.failSave != "" && sliceQCollectionName(model) == a.failSave {
		return errSliceQFault
	}
	return a.App.Save(model)
}

// sliceQEvent builds a routed-style RequestEvent for direct handler
// calls (fault injection and path values the mux cannot express).
// A nil body reader leaves Request.Body nil.
func sliceQEvent(
	app core.App, method, path, auth string, body io.Reader,
) (*core.RequestEvent, *httptest.ResponseRecorder) {
	req := httptest.NewRequest(method, path, body)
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

func sliceQResetWindowLimiter(wl *windowLimiter) {
	wl.mu.Lock()
	wl.entries = make(map[string]*windowEntry)
	wl.mu.Unlock()
}

// sliceQExhaustWindowLimiter spends ip's whole window budget without
// making limit-many requests.
func sliceQExhaustWindowLimiter(wl *windowLimiter, ip string) {
	wl.mu.Lock()
	wl.entries[ip] = &windowEntry{count: wl.limit, start: time.Now()}
	wl.mu.Unlock()
}

func sliceQDecode(t *testing.T, rec *httptest.ResponseRecorder) map[string]any {
	t.Helper()
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("response is not JSON (%v): %s", err, rec.Body.String())
	}
	return body
}

// ── pairing.go ───────────────────────────────────────────────────────

func TestSliceQ_PairingStoreEvictsExpiredAndRefusesOverCapacity(t *testing.T) {
	now := time.Now()
	store := &pairingStore{
		byCode:  make(map[string]*pairingSession),
		byToken: make(map[string]*pairingSession),
		max:     2,
	}
	expired := &pairingSession{
		Code: "EXPR-0001", PollToken: "tok-expired",
		ExpiresAt: now.Add(-time.Minute), Status: "pending",
	}
	live := &pairingSession{
		Code: "LIVE-0001", PollToken: "tok-live",
		ExpiresAt: now.Add(time.Minute), Status: "pending", MachineID: "tablet-1",
	}
	if !store.put(expired) || !store.put(live) {
		t.Fatal("seeding the store must succeed")
	}

	// A third put evicts the expired session instead of refusing: the
	// capacity bound counts live sessions, not corpses.
	fresh := &pairingSession{
		Code: "FRSH-0001", PollToken: "tok-fresh",
		ExpiresAt: now.Add(time.Minute), Status: "pending",
	}
	if !store.put(fresh) {
		t.Fatal("put must evict the expired session and accept the fresh one")
	}
	if _, ok := store.getByToken("tok-expired"); ok {
		t.Error("expired session still reachable by poll token after eviction")
	}
	if _, ok := store.getByCode("EXPR-0001"); ok {
		t.Error("expired session still reachable by code after eviction")
	}

	// getByCode returns a snapshot: mutating it must not mutate the
	// stored session a concurrent claim is working on.
	snap, ok := store.getByCode(" live-0001 ")
	if !ok {
		t.Fatal("live session not found by its formatted code")
	}
	snap.Status = "claimed"
	snap.MachineID = "attacker-tablet"
	again, ok := store.getByCode("LIVE-0001")
	if !ok || again.Status != "pending" || again.MachineID != "tablet-1" {
		t.Errorf("stored session mutated through snapshot: %+v", again)
	}

	// At capacity with only live sessions, put refuses and the live
	// sessions survive untouched.
	over := &pairingSession{
		Code: "OVER-0001", PollToken: "tok-over",
		ExpiresAt: now.Add(time.Minute), Status: "pending",
	}
	if store.put(over) {
		t.Error("put over capacity must refuse")
	}
	if _, ok := store.getByToken("tok-live"); !ok {
		t.Error("capacity refusal evicted a live session")
	}
}

func TestSliceQ_PairingHandlersRefuseMalformedAndShortInputs(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	sliceQResetWindowLimiter(pairingStartLimiter)
	sliceQResetWindowLimiter(pairingClaimLimiter)
	t.Cleanup(func() {
		sliceQResetWindowLimiter(pairingStartLimiter)
		sliceQResetWindowLimiter(pairingClaimLimiter)
	})
	seedTenant(t, app, "pairqtenant0001", "pairq-api-key-0001", "active")

	cases := []struct {
		name, path, auth, body, wantErr string
		wantCode                        int
	}{
		{"start malformed JSON", "/api/v1/pairing/start", "", `{"machine_id":`, "invalid JSON body", http.StatusBadRequest},
		{"claim malformed JSON", "/api/v1/pairing/claim", "", `{"code":`, "invalid JSON body", http.StatusBadRequest},
		{"poll malformed JSON", "/api/v1/pairing/poll", "", `{"poll_token":`, "invalid JSON body", http.StatusBadRequest},
		{"poll empty token", "/api/v1/pairing/poll", "", `{"poll_token":"  "}`, "poll_token is required", http.StatusBadRequest},
		{"claim short code", "/api/v1/pairing/claim", "Bearer secret-admin-key",
			`{"code":"ABC","tenant_id":"pairqtenant0001"}`, "valid 8-character pairing code required", http.StatusBadRequest},
		{"claim unknown tenant", "/api/v1/pairing/claim", "Bearer secret-admin-key",
			`{"code":"ABCD-1234","tenant_id":"missing00000001"}`, "tenant not found", http.StatusNotFound},
	}
	for _, tc := range cases {
		rec := doJSON(mux, http.MethodPost, tc.path, tc.auth, tc.body)
		if rec.Code != tc.wantCode {
			t.Errorf("%s: got %d, want %d: %s", tc.name, rec.Code, tc.wantCode, rec.Body.String())
			continue
		}
		if got := sliceQDecode(t, rec)["error"]; got != tc.wantErr {
			t.Errorf("%s: error = %v, want %q", tc.name, got, tc.wantErr)
		}
	}
}

func TestSliceQ_PairingStartAndClaimRateLimitsRefuse429(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	sliceQResetWindowLimiter(pairingStartLimiter)
	sliceQResetWindowLimiter(pairingClaimLimiter)
	t.Cleanup(func() {
		sliceQResetWindowLimiter(pairingStartLimiter)
		sliceQResetWindowLimiter(pairingClaimLimiter)
	})

	probe, _ := sliceQEvent(app, http.MethodPost, "/api/v1/pairing/start", "", nil)
	ip := probe.RealIP()

	sliceQExhaustWindowLimiter(pairingStartLimiter, ip)
	rec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "",
		`{"machine_id":"tablet-rate-limited"}`)
	if rec.Code != http.StatusTooManyRequests {
		t.Errorf("start over the limit: got %d, want 429: %s", rec.Code, rec.Body.String())
	}
	sliceQResetWindowLimiter(pairingStartLimiter)

	sliceQExhaustWindowLimiter(pairingClaimLimiter, ip)
	rec = doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "",
		`{"code":"ABCD-1234"}`)
	if rec.Code != http.StatusTooManyRequests {
		t.Errorf("claim over the limit: got %d, want 429: %s", rec.Code, rec.Body.String())
	}
}

func TestSliceQ_PairingStartCapacityRefusal503KeepsLiveSession(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	sliceQResetWindowLimiter(pairingStartLimiter)
	t.Cleanup(func() { sliceQResetWindowLimiter(pairingStartLimiter) })

	// Shrink the global store to one live session for this test, then
	// restore the original maps so other tests keep their sessions.
	live := &pairingSession{
		Code: "CAPQ-0001", PollToken: "tok-capacity-q",
		ExpiresAt: time.Now().Add(time.Minute), Status: "pending",
		MachineID: "tablet-capacity",
	}
	globalPairingStore.mu.Lock()
	savedCode, savedToken, savedMax := globalPairingStore.byCode, globalPairingStore.byToken, globalPairingStore.max
	globalPairingStore.byCode = map[string]*pairingSession{normalizePairingCode(live.Code): live}
	globalPairingStore.byToken = map[string]*pairingSession{live.PollToken: live}
	globalPairingStore.max = 1
	globalPairingStore.mu.Unlock()
	t.Cleanup(func() {
		globalPairingStore.mu.Lock()
		globalPairingStore.byCode, globalPairingStore.byToken, globalPairingStore.max = savedCode, savedToken, savedMax
		globalPairingStore.mu.Unlock()
	})

	rec := doJSON(mux, http.MethodPost, "/api/v1/pairing/start", "",
		`{"machine_id":"tablet-overflow"}`)
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("start at capacity: got %d, want 503: %s", rec.Code, rec.Body.String())
	}
	// The session already holding the slot is still pollable: capacity
	// refusal must not evict a pairing in progress.
	poll := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "",
		`{"poll_token":"tok-capacity-q"}`)
	if poll.Code != http.StatusOK || sliceQDecode(t, poll)["status"] != "pending" {
		t.Errorf("live session poll after refusal: %d %s", poll.Code, poll.Body.String())
	}
}

// ── release_pins.go ──────────────────────────────────────────────────

func TestSliceQ_ReleasePinsRefusalsAndDedupe(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	const admin = "Bearer secret-admin-key"
	pinsPath := "/api/v1/admin/release-channels/android/pins"

	// The read side is admin-only too: an unauthenticated GET must not
	// disclose the accepted set.
	if rec := doJSON(mux, http.MethodGet, pinsPath, "", ""); rec.Code != http.StatusUnauthorized {
		t.Errorf("unauthenticated GET pins: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	// Malformed JSON is a 400, not a silently-empty pin set.
	if rec := doJSON(mux, http.MethodPost, pinsPath, admin, `{"pins":[`); rec.Code != http.StatusBadRequest {
		t.Errorf("malformed pins body: got %d, want 400: %s", rec.Code, rec.Body.String())
	}

	// The same certificate in bare and keytool spelling is ONE pin:
	// storing it twice would inflate the bounded allow-list.
	spaced := strings.ToUpper(strings.Join(splitEvery(aPin, 2), ":"))
	rec := doJSON(mux, http.MethodPost, pinsPath, admin,
		`{"pins":["`+aPin+`","`+spaced+`"],"note":"same cert twice"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("duplicate-spelling pins: got %d: %s", rec.Code, rec.Body.String())
	}
	stored, err := loadReleaseChannel(app, "android")
	if err != nil || stored == nil {
		t.Fatalf("stored channel: err=%v rec=%v", err, stored)
	}
	if pins := acceptedPinsFromRecord(stored); len(pins) != 1 || pins[0] != aPin {
		t.Errorf("stored pins = %v, want exactly [%s]", pins, aPin)
	}

	// Direct-handler refusals the mux cannot express: a blank channel
	// on both verbs, and a nil body on the write.
	e, rec2 := sliceQEvent(app, http.MethodGet, pinsPath, admin, nil)
	e.Request.SetPathValue("channel", "  ")
	_ = handleAdminGetReleasePins(app)(e)
	if rec2.Code != http.StatusBadRequest {
		t.Errorf("GET blank channel: got %d, want 400: %s", rec2.Code, rec2.Body.String())
	}
	e, rec2 = sliceQEvent(app, http.MethodPost, pinsPath, admin, strings.NewReader(`{"pins":[],"note":"x"}`))
	e.Request.SetPathValue("channel", "")
	_ = handleAdminSetReleasePins(app)(e)
	if rec2.Code != http.StatusBadRequest {
		t.Errorf("POST blank channel: got %d, want 400: %s", rec2.Code, rec2.Body.String())
	}
	e, rec2 = sliceQEvent(app, http.MethodPost, pinsPath, admin, nil)
	e.Request.Body = nil // httptest substitutes NoBody; the guard is for a truly nil body
	e.Request.SetPathValue("channel", "android")
	_ = handleAdminSetReleasePins(app)(e)
	if rec2.Code != http.StatusBadRequest ||
		!strings.Contains(rec2.Body.String(), "JSON body required") {
		t.Errorf("POST nil body: got %d: %s", rec2.Code, rec2.Body.String())
	}

	// Set equality is order-insensitive but element-exact.
	if !samePinSet([]string{aPin, anotherPin}, []string{anotherPin, aPin}) {
		t.Error("samePinSet must ignore order")
	}
	if samePinSet([]string{aPin}, []string{anotherPin}) {
		t.Error("samePinSet must distinguish different fingerprints")
	}
}

func TestSliceQ_ReleasePinsStoreFaultsAre500AndWriteNothing(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	const admin = "Bearer secret-admin-key"
	pinsPath := "/api/v1/admin/release-channels/android/pins"

	seed := doJSON(mux, http.MethodPost, pinsPath, admin,
		`{"pins":["`+aPin+`"],"note":"initial"}`)
	if seed.Code != http.StatusOK {
		t.Fatalf("seed pins: %d %s", seed.Code, seed.Body.String())
	}
	assertStored := func(stage string) {
		t.Helper()
		stored, err := loadReleaseChannel(app, "android")
		if err != nil || stored == nil {
			t.Fatalf("%s: stored channel lost: err=%v rec=%v", stage, err, stored)
		}
		if pins := acceptedPinsFromRecord(stored); len(pins) != 1 || pins[0] != aPin {
			t.Errorf("%s: stored pins = %v, want unchanged [%s]", stage, pins, aPin)
		}
	}

	coll, err := app.FindCollectionByNameOrId(releaseChannelsCollection)
	if err != nil {
		t.Fatalf("release channels collection: %v", err)
	}

	// A genuine lookup failure (record + error) is a 500 on both verbs,
	// never "unpinned" and never a write over the stored set.
	lookupFault := &sliceQFaultApp{
		App: app, filterErrCollection: releaseChannelsCollection,
		filterErrRecord: core.NewRecord(coll),
	}
	e, rec := sliceQEvent(lookupFault, http.MethodGet, pinsPath, admin, nil)
	e.Request.SetPathValue("channel", "android")
	_ = handleAdminGetReleasePins(lookupFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("GET with lookup fault: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	e, rec = sliceQEvent(lookupFault, http.MethodPost, pinsPath, admin,
		strings.NewReader(`{"pins":["`+anotherPin+`"],"note":"rotation"}`))
	e.Request.SetPathValue("channel", "android")
	_ = handleAdminSetReleasePins(lookupFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("POST with lookup fault: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	assertStored("lookup fault")

	// Collection unavailable and save failure likewise refuse.
	for name, fault := range map[string]*sliceQFaultApp{
		"collection fault": {App: app, failCollection: releaseChannelsCollection},
		"save fault":       {App: app, failSave: releaseChannelsCollection},
	} {
		e, rec := sliceQEvent(fault, http.MethodPost, pinsPath, admin,
			strings.NewReader(`{"pins":["`+anotherPin+`"],"note":"rotation"}`))
		e.Request.SetPathValue("channel", "android")
		_ = handleAdminSetReleasePins(fault)(e)
		if rec.Code != http.StatusInternalServerError {
			t.Errorf("%s: got %d, want 500: %s", name, rec.Code, rec.Body.String())
		}
		assertStored(name)
	}

	// A corrupt stored value reads as the EMPTY set (Unknown), never as
	// a mismatch: absent/nil field, a JSON object where an array
	// belongs, and a value of a wholly wrong type.
	absent := core.NewRecord(coll)
	if pins := acceptedPinsFromRecord(absent); len(pins) != 0 {
		t.Errorf("absent accepted_pins = %v, want empty", pins)
	}
	nilValued := core.NewRecord(coll)
	nilValued.Set("accepted_pins", nil)
	if pins := acceptedPinsFromRecord(nilValued); len(pins) != 0 {
		t.Errorf("nil accepted_pins = %v, want empty", pins)
	}
	object := core.NewRecord(coll)
	object.Set("accepted_pins", map[string]any{"not": "an array"})
	if pins := acceptedPinsFromRecord(object); len(pins) != 0 {
		t.Errorf("object accepted_pins = %v, want empty", pins)
	}
	unmarshalable := core.NewRecord(coll)
	unmarshalable.Set("accepted_pins", func() {})
	if pins := acceptedPinsFromRecord(unmarshalable); len(pins) != 0 {
		t.Errorf("unmarshalable accepted_pins = %v, want empty", pins)
	}
}

// ── status.go ────────────────────────────────────────────────────────

func TestSliceQ_StatusRefusalsAndFaultFallbacks(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// "Bearer " with nothing after it is a 401 with the challenge
	// header, not a tenant lookup for the empty key.
	e, rec := sliceQEvent(app, http.MethodPost, "/api/v1/license/status",
		"Bearer ", strings.NewReader(`{}`))
	_ = handleStatus(app)(e)
	if rec.Code != http.StatusUnauthorized {
		t.Errorf("empty bearer key: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	if got := rec.Header().Get("WWW-Authenticate"); !strings.Contains(got, "Bearer") {
		t.Errorf("empty bearer key: WWW-Authenticate = %q, want a Bearer challenge", got)
	}

	// A suspended tenant gets the same generic 401 as an unknown key:
	// the response must not reveal that the key was real.
	seedTenant(t, app, "statqsuspend001", "statq-suspended-key", "suspended")
	rec = doJSON(mux, http.MethodPost, "/api/v1/license/status",
		"Bearer statq-suspended-key", `{}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("suspended tenant: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "suspended") {
		t.Errorf("suspended tenant response leaks the reason: %s", rec.Body.String())
	}

	// Subscription query failure fails closed with a generic 500:
	// inventing a free/inactive verdict would let clients cache a
	// lifecycle answer the server never actually read.
	seedTenant(t, app, "statqactive0001", "statq-active-key-01", "active")
	seedSubscription(t, app, "statqactive0001", "pro", "active")
	subFault := &sliceQFaultApp{App: app, failFilter: "subscriptions"}
	e, rec = sliceQEvent(subFault, http.MethodPost, "/api/v1/license/status",
		"Bearer statq-active-key-01", strings.NewReader(`{}`))
	_ = handleStatus(subFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("subscription fault: got %d, want 500 fail-closed: %s", rec.Code, rec.Body.String())
	}
	if body := sliceQDecode(t, rec); body["error"] != "subscription lookup failed" || body["tier"] != nil {
		t.Errorf("subscription fault body = %v, want generic error with no tier verdict", body)
	}

	// A revoke whose save fails fails closed (landed behaviour,
	// status_revoke_save_failclosed_test.go): answering 200 with
	// device_revoked=false plus a hardware token would assure the
	// caller a device it asked to revoke is clear to run, and
	// claiming a revocation that did not persist would strand the
	// operator's lockout. It must 500, mint no token, and leave
	// the machine unrevoked in the DB.
	seedMachine(t, app, "aaaa00000000009", "statqactive0001")
	saveFault := &sliceQFaultApp{App: app, failSave: "tenant_machines"}
	e, rec = sliceQEvent(saveFault, http.MethodPost, "/api/v1/license/status",
		"Bearer statq-active-key-01",
		strings.NewReader(`{"machine_id":"aaaa00000000009","revoke":true}`))
	_ = handleStatus(saveFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("revoke save fault: got %d, want 500 fail-closed: %s", rec.Code, rec.Body.String())
	}
	if body := sliceQDecode(t, rec); body["error"] != "machine revoke failed" || body["device_revoked"] != nil || body["hardware_token"] != nil {
		t.Errorf("revoke save fault body = %v, want generic error, no verdict, no token", body)
	}
	machine, err := app.FindFirstRecordByData("tenant_machines", "machine_id", "aaaa00000000009")
	if err != nil {
		t.Fatalf("machine lookup: %v", err)
	}
	if !machine.GetDateTime("revoked_at").IsZero() {
		t.Error("machine marked revoked in DB despite the failed save")
	}
}

func TestSliceQ_MintHardwareTokenSigningFallbacks(t *testing.T) {
	prev := privateKey
	t.Cleanup(func() { privateKey = prev })

	// A key too small to sign with (message-too-long) must still yield
	// a deterministic fallback token, never an empty one or a panic.
	privateKey = &rsa.PrivateKey{
		PublicKey: rsa.PublicKey{N: big.NewInt(1 << 62), E: 65537},
		D:         big.NewInt(1),
	}
	tok := mintHardwareToken("tenant-q", "machine-q", "fp-q", 1700000000)
	if !strings.HasPrefix(tok, "hwt_") || !strings.HasSuffix(tok, "_1700000000") {
		t.Errorf("fallback token = %q, want hwt_<hash>_1700000000", tok)
	}
	if again := mintHardwareToken("tenant-q", "machine-q", "fp-q", 1700000000); again != tok {
		t.Errorf("fallback token not deterministic: %q vs %q", tok, again)
	}
	if other := mintHardwareToken("tenant-q", "machine-q", "fp-other", 1700000000); other == tok {
		t.Error("fallback token must bind the fingerprint")
	}

	// Note: the short-signature arm of mintHardwareToken is defensive
	// only — an RSA PKCS#1 v1.5 signature over a SHA-256 digest is at
	// least 62 bytes, so a successful signDetached never returns a
	// signature short enough to take it.
}

// ── pause.go ─────────────────────────────────────────────────────────

func TestSliceQ_PauseRefusalsAndSaveFaults(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	// Malformed JSON is a 400 before any tenant lookup; an unknown key
	// with a well-formed body is the generic 401.
	if rec := doJSON(mux, http.MethodPost, "/api/v1/license/pause",
		"Bearer whatever-key", `{"pause_months":`); rec.Code != http.StatusBadRequest {
		t.Errorf("pause malformed JSON: got %d, want 400: %s", rec.Code, rec.Body.String())
	}
	resetLimiterBuckets()
	if rec := doJSON(mux, http.MethodPost, "/api/v1/license/pause",
		"Bearer no-such-api-key-q", `{"pause_months":1}`); rec.Code != http.StatusUnauthorized {
		t.Errorf("pause unknown key: got %d, want 401: %s", rec.Code, rec.Body.String())
	}

	// API-key pause whose save fails: 500, subscription still active.
	seedTenant(t, app, "pauseqtenant001", "pauseq-api-key-001", "active")
	seedSubscriptionForPause(t, app, "pauseqtenant001", "plus", "active")
	resetLimiterBuckets()
	saveFault := &sliceQFaultApp{App: app, failSave: "subscriptions"}
	e, rec := sliceQEvent(saveFault, http.MethodPost, "/api/v1/license/pause",
		"Bearer pauseq-api-key-001", strings.NewReader(`{"pause_months":1}`))
	_ = handlePause(saveFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("pause save fault: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if sub := webResumeSub(t, app, "pauseqtenant001"); sub.GetString("status") != "active" {
		t.Errorf("subscription status after failed pause = %q, want active", sub.GetString("status"))
	}

	// Web pause: a subscription query failure and a save failure are
	// both honest 500s, and neither moves the subscription.
	token := seedWebResumeTenant(t, app, "pauseqweb000001", "active", time.Time{}, time.Time{})
	queryFault := &sliceQFaultApp{App: app, failFilter: "subscriptions"}
	e, rec = sliceQEvent(queryFault, http.MethodPost, webPausePath,
		"Bearer "+token, strings.NewReader(`{"pause_months":1}`))
	_ = handleWebPauseSubscription(queryFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("web pause query fault: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	sliceQResetWindowLimiter(webPauseLimiter)
	e, rec = sliceQEvent(saveFault, http.MethodPost, webPausePath,
		"Bearer "+token, strings.NewReader(`{"pause_months":1}`))
	_ = handleWebPauseSubscription(saveFault)(e)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("web pause save fault: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if sub := webResumeSub(t, app, "pauseqweb000001"); sub.GetString("status") != "active" {
		t.Errorf("web subscription status after faults = %q, want active", sub.GetString("status"))
	}
}

// ── revenue_events.go / revenue_adjustments.go ───────────────────────

func TestSliceQ_RevenueLedgerFaults(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "revq@test.com")

	checkRevenueEventFaults(t, app, tenantID)
	checkRevenueAdjustmentFaults(t, app, tenantID)

	// The no-rows classifier: nil is not "no rows", a genuine query
	// failure is not "no rows" — only the not-found shapes are.
	if isNoRowsError(nil) {
		t.Error("isNoRowsError(nil) must be false")
	}
	if isNoRowsError(errors.New("database is locked")) {
		t.Error("isNoRowsError must not swallow real failures")
	}
	if !isNoRowsError(errors.New("sql: no rows in result set")) {
		t.Error("isNoRowsError must recognise the sql no-rows shape")
	}
}

// checkRevenueEventFaults pins saveRevenueEvent fault arms.
func checkRevenueEventFaults(t *testing.T, app core.App, tenantID string) {
	t.Helper()
	event := func(id string) revenueEvent {
		return revenueEvent{
			Provider: "paddle", EventID: id, TenantID: tenantID,
			TierKey: "pro", NativeAmountMinor: 999, NativeCurrency: "USD",
		}
	}
	// A lookup failure that is not "no rows" falls through to the
	// insert (the unique index is the dedup backstop): the payment is
	// still recorded, exactly once.
	lookupFault := &sliceQFaultApp{App: app, failData: "revenue_events"}
	saved, err := saveRevenueEvent(lookupFault, event("evt-q-lookup-fault"))
	if err != nil || !saved {
		t.Fatalf("event lookup fault: saved=%v err=%v, want recorded", saved, err)
	}
	if _, err := app.FindFirstRecordByData("revenue_events", "event_id", "evt-q-lookup-fault"); err != nil {
		t.Errorf("event row missing after lookup-fault fallthrough: %v", err)
	}
	// Collection and save failures surface as errors and record nothing.
	for name, fault := range map[string]*sliceQFaultApp{
		"collection": {App: app, failCollection: "revenue_events"},
		"save":       {App: app, failSave: "revenue_events"},
	} {
		id := "evt-q-" + name + "-fault"
		saved, err := saveRevenueEvent(fault, event(id))
		if err == nil || saved {
			t.Errorf("event %s fault: saved=%v err=%v, want error", name, saved, err)
		}
		if row, _ := app.FindFirstRecordByData("revenue_events", "event_id", id); row != nil {
			t.Errorf("event %s fault still recorded a row", name)
		}
	}

}

// checkRevenueAdjustmentFaults pins saveRevenueAdjustment fault arms.
func checkRevenueAdjustmentFaults(t *testing.T, app core.App, tenantID string) {
	t.Helper()
	adjustment := func(id string) revenueAdjustment {
		return revenueAdjustment{
			Provider: "paddle", EventID: id, TenantID: tenantID,
			Kind: "refund", NativeAmountMinor: 999, NativeCurrency: "USD",
		}
	}
	adjLookupFault := &sliceQFaultApp{App: app, failData: "revenue_adjustments"}
	saved, err := saveRevenueAdjustment(adjLookupFault, adjustment("adj-q-lookup-fault"))
	if err != nil || !saved {
		t.Fatalf("adjustment lookup fault: saved=%v err=%v, want recorded", saved, err)
	}
	for name, fault := range map[string]*sliceQFaultApp{
		"collection": {App: app, failCollection: "revenue_adjustments"},
		"save":       {App: app, failSave: "revenue_adjustments"},
	} {
		id := "adj-q-" + name + "-fault"
		saved, err := saveRevenueAdjustment(fault, adjustment(id))
		if err == nil || saved {
			t.Errorf("adjustment %s fault: saved=%v err=%v, want error", name, saved, err)
		}
		if row, _ := app.FindFirstRecordByData("revenue_adjustments", "event_id", id); row != nil {
			t.Errorf("adjustment %s fault still recorded a row", name)
		}
	}
}

// ── provider_revenue.go ──────────────────────────────────────────────

func TestSliceQ_ProviderRevenueScanFaultsKeepSnapshotConsistent(t *testing.T) {
	resetProviderRevenueCache()
	t.Cleanup(resetProviderRevenueCache)
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "provq@test.com")

	// Events scan failure: an empty but well-formed snapshot (non-nil
	// maps the dashboard can index), never a nil entry.
	eventsFault := &sliceQFaultApp{App: app, failFilter: "revenue_events"}
	rev := loadProviderRevenue(eventsFault)
	if rev == nil || rev.ByMonth == nil || rev.Providers == nil {
		t.Fatalf("events fault snapshot = %+v, want non-nil maps", rev)
	}
	if rev.LifetimeUsd != 0 || rev.LifetimeIdr != 0 || len(rev.ByMonth) != 0 {
		t.Errorf("events fault snapshot carries figures: %+v", rev)
	}
	if rev.UpdatedAt.IsZero() {
		t.Error("events fault snapshot must still stamp UpdatedAt for the cache TTL")
	}

	// Adjustments scan failure after a successful gross scan: the
	// monthly buckets and the lifetime totals must agree. Returning
	// buckets with zero lifetimes would show the dashboard a month of
	// gross and a lifetime of nothing.
	col, err := app.FindCollectionByNameOrId("revenue_events")
	if err != nil {
		t.Fatalf("revenue_events collection: %v", err)
	}
	pad := core.NewRecord(col)
	pad.Set("event_id", "evt-q-provider-fault")
	pad.Set("provider", "paddle")
	pad.Set("tenant_id", tenantID)
	pad.Set("currency", "USD")
	pad.Set("amount_usd", 42.50)
	pad.Set("amount_idr", 680000)
	if err := app.Save(pad); err != nil {
		t.Fatalf("seed revenue event: %v", err)
	}
	adjFault := &sliceQFaultApp{App: app, failFilter: "revenue_adjustments"}
	rev = loadProviderRevenue(adjFault)
	curKey := time.Now().UTC().Format("2006-01")
	if m, ok := rev.ByMonth[curKey]; !ok || m.Usd != 42.50 || m.Idr != 680000 {
		t.Errorf("adjustments fault month bucket = %+v (present=%v), want gross preserved", m, ok)
	}
	if rev.LifetimeUsd != 42.50 || rev.LifetimeIdr != 680000 {
		t.Errorf("adjustments fault lifetimes = %v/%v, want 42.50/680000 to match the buckets",
			rev.LifetimeUsd, rev.LifetimeIdr)
	}
	if rev.LifetimePaddleUsd != 42.50 || rev.LifetimePaddleIdr != 680000 {
		t.Errorf("adjustments fault paddle lifetimes = %v/%v, want 42.50/680000",
			rev.LifetimePaddleUsd, rev.LifetimePaddleIdr)
	}
	if rev.LifetimeRefundUsd != 0 || rev.LifetimeRefundIdr != 0 {
		t.Errorf("adjustments fault refund lifetimes = %v/%v, want 0 (scan failed)",
			rev.LifetimeRefundUsd, rev.LifetimeRefundIdr)
	}
}

// ── quota_effect.go ──────────────────────────────────────────────────

func TestSliceQ_QuotaDetectorFaultsAndOrphanRow(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()

	// Subscription scan failure reports nobody rather than guessing.
	subFault := &sliceQFaultApp{App: app, failFilter: "subscriptions"}
	if found := findTenantsOverPosQuota(subFault); len(found) != 0 {
		t.Errorf("subscription fault reported %+v, want nobody", found)
	}

	// An orphan subscription (no tenant) is skipped, not reported and
	// not a crash — even though its cap is exceeded on paper.
	subColl, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatalf("subscriptions collection: %v", err)
	}
	orphan := core.NewRecord(subColl)
	orphan.Set("status", "active")
	orphan.Set("tier_key", "pro")
	orphan.Set("max_pos_instances", 1)
	orphanApp := &sliceQFaultApp{
		App:           app,
		filterRecords: map[string][]*core.Record{"subscriptions": {orphan}},
	}
	if found := findTenantsOverPosQuota(orphanApp); len(found) != 0 {
		t.Errorf("orphan subscription reported %+v, want skipped", found)
	}

	// A device-query failure for one tenant must not abort the sweep:
	// the other over-quota tenant still reports.
	tenantA := seedLifecycleTenant(t, app, "quotaq-a@test.com", "active")
	seedSubscriptionWithLimits(t, app, tenantA.Id, "pro", "active", 1, 1, "[]")
	seedQuotaMachine(t, app, tenantA.Id, quotaDevA, false)
	seedQuotaMachine(t, app, tenantA.Id, quotaDevB, false)
	tenantB := seedLifecycleTenant(t, app, "quotaq-b@test.com", "active")
	seedSubscriptionWithLimits(t, app, tenantB.Id, "pro", "active", 1, 1, "[]")
	seedQuotaMachine(t, app, tenantB.Id, quotaDevC, false)
	seedQuotaMachine(t, app, tenantB.Id, quotaDevD, false)

	machineFault := &sliceQFaultApp{App: app, failMachineTenant: tenantA.Id}
	found := findTenantsOverPosQuota(machineFault)
	if len(found) != 1 || found[0].tenantID != tenantB.Id {
		t.Errorf("machine fault for tenant A: found %+v, want only tenant B", found)
	}
}

// ── env_url.go ───────────────────────────────────────────────────────

func TestSliceQ_EnvURLRemainderRefusals(t *testing.T) {
	// A hostless authority and an escaped path must never validate:
	// both would let the credential-bearing request go somewhere other
	// than the origin the shape checks approved.
	for _, raw := range []string{
		"https://:8443/pfx",
		"https://sync.example.com/%61dmin",
		"https://sync.example.com/pfx%2fadmin",
	} {
		if got, ok := validatedSyncBaseURL(raw); ok {
			t.Errorf("validatedSyncBaseURL(%q) = (%q, true), want refusal", raw, got)
		}
	}
	// The Discord loopback allowance is origin-only (a stub base), and
	// the webhook id/token segments must be present and well-formed.
	for _, raw := range []string{
		"http://127.0.0.1:18080/hook",
		"https://discord.com/api/webhooks//abcDEF-123_456",
		"https://discord.com/api/webhooks/123456789/",
		"https://discord.com/api/webhooks/123456789/abc!def",
	} {
		if got, ok := validatedDiscordWebhookURL(raw); ok {
			t.Errorf("validatedDiscordWebhookURL(%q) = (%q, true), want refusal", raw, got)
		}
	}
	// The token alphabet itself: Discord tokens are alphanumerics plus
	// '-', '_' and '.'; anything else (here '!') is not a token, even
	// when the URL parser refuses the spelling before this check.
	if !isDiscordWebhookToken("abcDEF-123_456.xyz") {
		t.Error("isDiscordWebhookToken must accept the Discord token alphabet")
	}
	if isDiscordWebhookToken("abc!def") || isDiscordWebhookToken("") {
		t.Error("isDiscordWebhookToken must reject characters outside its alphabet")
	}
}

// ── sync_terminals.go ────────────────────────────────────────────────

func TestSliceQ_SyncTerminalRefusals(t *testing.T) {
	// No admin key configured: refuse before any request is made, so
	// the sync service never sees an unauthenticated registration.
	var hits int
	counting := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits++
		_, _ = io.WriteString(w, `{"terminal_id":"mach-q","device_secret":"ds-q"}`)
	}))
	defer counting.Close()
	t.Setenv("OZ_SYNC_API_URL", counting.URL)
	t.Setenv("OZ_ADMIN_KEY", "")
	if _, err := registerSyncTerminal("mach-q", "tenant-q"); err == nil ||
		!strings.Contains(err.Error(), "OZ_ADMIN_KEY") {
		t.Errorf("missing admin key: err = %v, want OZ_ADMIN_KEY refusal", err)
	}
	if hits != 0 {
		t.Errorf("sync service contacted %d time(s) without an admin key", hits)
	}
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	// Unreachable sync service: an honest unreachable error, no
	// credential.
	dead := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
	deadURL := dead.URL
	dead.Close()
	t.Setenv("OZ_SYNC_API_URL", deadURL)
	if cred, err := registerSyncTerminal("mach-q", "tenant-q"); err == nil ||
		!strings.Contains(err.Error(), "unreachable") || cred != nil {
		t.Errorf("unreachable sync: cred=%+v err=%v, want unreachable refusal", cred, err)
	}

	// A 200 with a non-JSON body, and a 200 missing the secret, are
	// both refusals — a half-credential must never be handed to a
	// tablet as if it could sync.
	for name, body := range map[string]string{
		"non-JSON body":    `not-json`,
		"missing secret":   `{"terminal_id":"mach-q"}`,
		"missing terminal": `{"device_secret":"ds-q"}`,
	} {
		stub, _ := syncStub(t, http.StatusOK, body)
		t.Setenv("OZ_SYNC_API_URL", stub.URL)
		cred, err := registerSyncTerminal("mach-q", "tenant-q")
		if err == nil || cred != nil {
			t.Errorf("%s: cred=%+v err=%v, want refusal", name, cred, err)
		}
		stub.Close()
	}
	// The link payload says issued=false for the half-credential case.
	stub, _ := syncStub(t, http.StatusOK, `{"terminal_id":"mach-q"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	if payload := terminalPayloadForLink("mach-q", "tenant-q"); payload["issued"] != false {
		t.Errorf("half-credential payload = %v, want issued=false", payload)
	}
}

// ── mask.go / server_hardening.go ────────────────────────────────────

func TestSliceQ_MaskEmailAndBodyCapNilGuards(t *testing.T) {
	// Whitespace/control characters anywhere in the address mask it
	// entirely: echoing any of it would let attacker text forge log
	// lines through the masked form.
	for _, email := range []string{
		"lead name@example.com",
		"lead\tname@example.com",
		"lead@exa mple.com",
		"lead@example.com\nFAKE LOG LINE",
	} {
		if got := maskEmail(email); got != "***" {
			t.Errorf("maskEmail(%q) = %q, want ***", email, got)
		}
	}
	if got := maskEmail("lead@example.com"); got != "l***@example.com" {
		t.Errorf("maskEmail normal = %q, want l***@example.com", got)
	}

	// The router body cap is a no-op on an event with no request (or
	// no body), never a panic in the middleware chain.
	applyLicenseBodyCap(&core.RequestEvent{})
	e, _ := sliceQEvent(nil, http.MethodGet, "/api/v1/license/crl", "", nil)
	applyLicenseBodyCap(e)
}
