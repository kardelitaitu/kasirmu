package main

// Slice 2 of web_exchange hardening: validate-before-burn ordering at
// consume and the tenant-active check at issue. No refusal may burn a
// one-time code — only the successful atomic take spends it — so a
// transient refusal (suspension lifted, database recovered, entropy
// restored, origin session restored) leaves the same code retryable
// inside its TTL. Issue refuses a non-active tenant before the store
// ceiling, mint budget, and session touch, so a suspended tenant
// neither burns budget nor keeps its session alive by retrying.

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/pocketbase/dbx"
	"github.com/pocketbase/pocketbase/core"
)

// exchangeTenantFaultApp injects a tenants FindRecordById failure
// (generic database error or wrapped sql.ErrNoRows) while delegating
// everything else, mirroring the revoke fault wrapper.
type exchangeTenantFaultApp struct {
	core.App
	err error
}

func (a *exchangeTenantFaultApp) FindRecordById(
	collectionModelOrIdentifier any,
	recordID string,
	optFilters ...func(q *dbx.SelectQuery) error,
) (*core.Record, error) {
	if sliceQCollectionName(collectionModelOrIdentifier) == "tenants" && a.err != nil {
		return nil, a.err
	}
	return a.App.FindRecordById(collectionModelOrIdentifier, recordID, optFilters...)
}

func exchangeConsumeVia(app core.App, code string) *httptest.ResponseRecorder {
	e, rec := sliceQEvent(app, http.MethodPost, "/api/v1/web/exchange-consume", "",
		strings.NewReader(`{"code":"`+code+`"}`))
	_ = handleExchangeConsume(app)(e)
	return rec
}

func exchangeIssueVia(app core.App, token string) *httptest.ResponseRecorder {
	e, rec := sliceQEvent(app, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, nil)
	_ = handleExchangeIssue(app)(e)
	return rec
}

func setExchangeTenantStatus(t *testing.T, app core.App, tenantID, status string) {
	t.Helper()
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("find tenant: %v", err)
	}
	tenant.Set("status", status)
	if err := app.Save(tenant); err != nil {
		t.Fatalf("set tenant status %q: %v", status, err)
	}
}

// A tenant suspended inside the code TTL is refused with the uniform
// 401, but the refusal must not burn the code: reactivated moments
// later (still inside the TTL), the same code consumes successfully,
// and only that successful take spends it.
func TestExchangeConsume_SuspendedThenReactivatedRetrySucceeds(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-reactivate@test.com")
	code := issueExchangeCode(t, mux, token)

	setExchangeTenantStatus(t, app, tenantID, "suspended")
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("consume while suspended: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid or expired code") {
		t.Errorf("expected uniform invalid-or-expired error, got %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"token"`) {
		t.Errorf("no token may be issued while suspended: %s", rec.Body.String())
	}

	setExchangeTenantStatus(t, app, tenantID, "active")
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("retry after reactivation: expected 200 (refusal must not burn), got %d: %s", rec.Code, rec.Body.String())
	}
	var body struct {
		Token string `json:"token"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil || body.Token == "" {
		t.Fatalf("expected a session token, got %s err %v", rec.Body.String(), err)
	}
	if got := webOtpStore.getSession(hashWebToken(body.Token)); got != tenantID {
		t.Errorf("retry session resolves to %q, want %q", got, tenantID)
	}

	// The successful take is the single-use gate: replay is refused.
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("replay after successful retry: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
}

// A tenant-lookup database failure is not an invalid code: consume
// answers an honest 500 (never the uniform 401 that would masquerade
// as a bad code) and does not burn the code, so the retry after the
// database recovers succeeds. A wrapped sql.ErrNoRows stays the
// uniform 401 — and likewise does not burn.
func TestExchangeConsume_TenantLookupDBError500DoesNotBurn(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-db-fault@test.com")
	code := issueExchangeCode(t, mux, token)

	dbFault := &exchangeTenantFaultApp{App: app, err: errors.New("injected tenant lookup fault")}
	rec := exchangeConsumeVia(dbFault, code)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("consume with tenant DB fault: expected 500, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "invalid or expired code") {
		t.Errorf("DB fault must not masquerade as an invalid code: %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"token"`) || strings.Contains(rec.Body.String(), tenantID) {
		t.Errorf("500 must disclose no token or tenant, got %s", rec.Body.String())
	}

	notFound := &exchangeTenantFaultApp{App: app, err: fmt.Errorf("query: %w", sql.ErrNoRows)}
	rec = exchangeConsumeVia(notFound, code)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("consume with wrapped ErrNoRows: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid or expired code") {
		t.Errorf("expected uniform invalid-or-expired error, got %s", rec.Body.String())
	}

	rec = exchangeConsumeVia(app, code)
	if rec.Code != http.StatusOK {
		t.Fatalf("retry after lookup faults: expected 200 (no refusal may burn), got %d: %s", rec.Code, rec.Body.String())
	}
	var body struct {
		Token string `json:"token"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil || body.Token == "" {
		t.Fatalf("expected a session token, got %s err %v", rec.Body.String(), err)
	}
	if got := webOtpStore.getSession(hashWebToken(body.Token)); got != tenantID {
		t.Errorf("retry session resolves to %q, want %q", got, tenantID)
	}
}

// Origin-session liveness is validated before the take: a refusal
// while the origin session is gone does not burn the code, so if the
// origin session is restored inside the TTL the same code consumes.
func TestExchangeConsume_OriginRefusalDoesNotBurn(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-origin-retry@test.com")
	code := issueExchangeCode(t, mux, token)

	webOtpStore.deleteSession(hashWebToken(token))
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("consume after origin logout: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}

	webOtpStore.createSession(hashWebToken(token), tenantID)
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("retry with origin restored: expected 200 (refusal must not burn), got %d: %s", rec.Code, rec.Body.String())
	}
}

// Validate-before-burn must not weaken single-use: many concurrent
// consumers of one code (all able to peek and validate) yield exactly
// one session; every race loser gets the uniform 401 and its
// pre-generated token is discarded, never stored.
func TestExchangeConsume_ConcurrentDoubleConsumeExactlyOneSucceeds(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-race@test.com")
	code := issueExchangeCode(t, mux, token)

	webOtpStore.mu.Lock()
	sessionsBefore := len(webOtpStore.sessions)
	webOtpStore.mu.Unlock()

	const racers = 8
	start := make(chan struct{})
	codes := make([]int, racers)
	var wg sync.WaitGroup
	for i := 0; i < racers; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			<-start
			rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
			codes[i] = rec.Code
		}(i)
	}
	close(start)
	wg.Wait()

	succeeded, refused := 0, 0
	for _, status := range codes {
		switch status {
		case http.StatusOK:
			succeeded++
		case http.StatusUnauthorized:
			refused++
		default:
			t.Errorf("racer got unexpected status %d", status)
		}
	}
	if succeeded != 1 || refused != racers-1 {
		t.Fatalf("concurrent consume: %d succeeded, %d refused; want exactly 1 and %d", succeeded, refused, racers-1)
	}

	webOtpStore.mu.Lock()
	sessionsAfter := len(webOtpStore.sessions)
	webOtpStore.mu.Unlock()
	if sessionsAfter != sessionsBefore+1 {
		t.Errorf("exactly one successor session may be stored: before %d, after %d (tenant %q)", sessionsBefore, sessionsAfter, tenantID)
	}
}

// Issue refuses a suspended tenant with the uniform session 401
// (set-password precedent) before the ceiling, mint budget, and
// session touch: retrying while suspended spends no budget, stores
// no code, and does not extend the session. After reactivation the
// same session mints and consumes normally.
func TestExchangeIssue_RefusesSuspendedTenantWithoutBurningBudgetOrTouch(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-issue-suspended@test.com")

	parkedExpiry := time.Now().Add(time.Minute)
	webOtpStore.mu.Lock()
	sess, ok := webOtpStore.sessions[hashWebToken(token)]
	if !ok {
		webOtpStore.mu.Unlock()
		t.Fatal("seeded session missing")
	}
	sess.expiresAt = parkedExpiry
	webOtpStore.mu.Unlock()

	setExchangeTenantStatus(t, app, tenantID, "suspended")

	// More attempts than the whole mint budget: none may spend it.
	for i := 0; i < exchangeIssueMax+5; i++ {
		rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+token, "")
		if rec.Code != http.StatusUnauthorized {
			t.Fatalf("issue while suspended %d: expected 401, got %d: %s", i, rec.Code, rec.Body.String())
		}
		if !strings.Contains(rec.Body.String(), "invalid or expired session") {
			t.Errorf("expected uniform invalid-or-expired session error, got %s", rec.Body.String())
		}
		if strings.Contains(rec.Body.String(), `"code"`) {
			t.Errorf("no code may be disclosed while suspended: %s", rec.Body.String())
		}
	}

	exchangeIssueLimiter.mu.Lock()
	_, limiterSeen := exchangeIssueLimiter.entries[tenantID]
	exchangeIssueLimiter.mu.Unlock()
	if limiterSeen {
		t.Error("suspended issue attempts must not spend mint budget")
	}

	webExchangeStore.mu.Lock()
	stored := 0
	for _, entry := range webExchangeStore.entries {
		if entry.tenantID == tenantID {
			stored++
		}
	}
	webExchangeStore.mu.Unlock()
	if stored != 0 {
		t.Errorf("suspended issue must store no code, got %d", stored)
	}

	webOtpStore.mu.Lock()
	sess, ok = webOtpStore.sessions[hashWebToken(token)]
	var expiryAfter time.Time
	if ok {
		expiryAfter = sess.expiresAt
	}
	webOtpStore.mu.Unlock()
	if !ok {
		t.Fatal("session must survive suspended issue attempts")
	}
	if !expiryAfter.Equal(parkedExpiry) {
		t.Errorf("suspended issue must not touch session expiry: parked %v, after %v", parkedExpiry, expiryAfter)
	}

	setExchangeTenantStatus(t, app, tenantID, "active")
	code := issueExchangeCode(t, mux, token)
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("consume after reactivation: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
}

// A session whose tenant no longer exists cannot mint: same uniform
// 401 as an expired session, no code stored.
func TestExchangeIssue_RefusesMissingTenant(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "exchange-issue-orphan-seed@test.com")

	orphanToken := "exchange-issue-orphan-session-token"
	webOtpStore.createSession(hashWebToken(orphanToken), "no-such-tenant")
	rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-issue", "Bearer "+orphanToken, "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("issue for missing tenant: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "invalid or expired session") {
		t.Errorf("expected uniform invalid-or-expired session error, got %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"code"`) {
		t.Errorf("no code may be disclosed for a missing tenant: %s", rec.Body.String())
	}
}

// A tenant-lookup database failure at issue is an honest 500, not a
// session 401, and spends neither mint budget nor the session touch;
// the retry against the recovered database mints normally.
func TestExchangeIssue_TenantLookupDBError500WithoutBurningBudgetOrTouch(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "exchange-issue-db-fault@test.com")

	parkedExpiry := time.Now().Add(time.Minute)
	webOtpStore.mu.Lock()
	sess, ok := webOtpStore.sessions[hashWebToken(token)]
	if !ok {
		webOtpStore.mu.Unlock()
		t.Fatal("seeded session missing")
	}
	sess.expiresAt = parkedExpiry
	webOtpStore.mu.Unlock()

	dbFault := &exchangeTenantFaultApp{App: app, err: errors.New("injected tenant lookup fault")}
	rec := exchangeIssueVia(dbFault, token)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("issue with tenant DB fault: expected 500, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "invalid or expired session") {
		t.Errorf("DB fault must not masquerade as an expired session: %s", rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), `"code"`) {
		t.Errorf("500 must disclose no code, got %s", rec.Body.String())
	}

	exchangeIssueLimiter.mu.Lock()
	_, limiterSeen := exchangeIssueLimiter.entries[tenantID]
	exchangeIssueLimiter.mu.Unlock()
	if limiterSeen {
		t.Error("DB-fault issue must not spend mint budget")
	}

	webOtpStore.mu.Lock()
	sess, ok = webOtpStore.sessions[hashWebToken(token)]
	var expiryAfter time.Time
	if ok {
		expiryAfter = sess.expiresAt
	}
	webOtpStore.mu.Unlock()
	if !ok || !expiryAfter.Equal(parkedExpiry) {
		t.Errorf("DB-fault issue must not touch session expiry: parked %v, after %v (present %v)", parkedExpiry, expiryAfter, ok)
	}

	code := issueExchangeCode(t, mux, token)
	rec = doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", `{"code":"`+code+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("consume after DB recovery: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
}

// peek is the validate-before-burn read: it returns a snapshot copy
// of a live entry (mutating it cannot corrupt the store), reports
// unknown/expired codes as absent, and never consumes — the atomic
// consume afterwards still succeeds exactly once.
func TestExchangeStorePeek_SnapshotExpiryAwareAndNonConsuming(t *testing.T) {
	s := &exchangeStore{entries: make(map[string]*exchangeEntry), max: 2}
	now := time.Now()
	code, err := s.mint("t-peek", "origin-hash", now, now.Add(time.Hour))
	if err != nil || code == "" {
		t.Fatalf("mint: code %q err %v", code, err)
	}

	assertExchangePeekSnapshotCopy(t, s, code)
	if s.peek(strings.Repeat("b", 48)) != nil {
		t.Error("peek of an unknown code must report absent")
	}
	assertExchangePeekExpiredAbsent(t, s, code, now)
	assertExchangePeekLiveConsumesOnce(t, s, now)
}

// assertExchangePeekSnapshotCopy pins that peek returns the live
// entry as a copy: mutating the snapshot cannot corrupt the store.
func assertExchangePeekSnapshotCopy(t *testing.T, s *exchangeStore, code string) {
	t.Helper()
	snapshot := s.peek(code)
	if snapshot == nil || snapshot.tenantID != "t-peek" || snapshot.originTokenHash != "origin-hash" {
		t.Fatalf("peek must return the live entry, got %+v", snapshot)
	}
	snapshot.tenantID = "mutated"
	if again := s.peek(code); again == nil || again.tenantID != "t-peek" {
		t.Errorf("peek must return a snapshot copy; store mutated to %+v", again)
	}
}

// assertExchangePeekExpiredAbsent pins that an expired code peeks
// as absent but is left for the sweep: peek never mutates the store.
func assertExchangePeekExpiredAbsent(t *testing.T, s *exchangeStore, code string, now time.Time) {
	t.Helper()
	s.mu.Lock()
	s.entries[hashExchangeCode(code)].expiresAt = now.Add(-time.Second)
	s.mu.Unlock()
	if s.peek(code) != nil {
		t.Error("peek of an expired code must report absent")
	}
	s.mu.Lock()
	_, stillStored := s.entries[hashExchangeCode(code)]
	s.mu.Unlock()
	if !stillStored {
		t.Error("peek must not delete the expired entry it refused")
	}
}

// assertExchangePeekLiveConsumesOnce pins that a live code survives
// peeking and still consumes exactly once.
func assertExchangePeekLiveConsumesOnce(t *testing.T, s *exchangeStore, now time.Time) {
	t.Helper()
	live, err := s.mint("t-peek-live", "", now, now.Add(time.Hour))
	if err != nil || live == "" {
		t.Fatalf("mint live: code %q err %v", live, err)
	}
	if s.peek(live) == nil {
		t.Fatal("peek of a live code must succeed")
	}
	if entry := s.consume(live); entry == nil || entry.tenantID != "t-peek-live" {
		t.Fatalf("consume after peek must return the entry, got %+v", entry)
	}
	if s.consume(live) != nil || s.peek(live) != nil {
		t.Error("taken code must stay spent for both consume and peek")
	}
}
