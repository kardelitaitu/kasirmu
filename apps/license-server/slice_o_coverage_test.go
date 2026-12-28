package main

// Wave-3 slice O refusal/failure tests for the remaining mid-size files:
// identities.go, identities_web.go, desktop_link_email.go, attest.go and
// the api_key.go remainder. (pending_store.go has its own test file.)
//
// The arms pinned here are the ones a happy-path suite never reaches:
// missing collections, persistence failures injected through PocketBase
// hooks, the unique-index race loser in each resolveIdentity branch,
// budget consumption by malformed probing, and legacy api_key rows that
// must be skipped — never authenticated — by the slow-path scan.

import (
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// ── identities.go: collection bootstrap ─────────────────────────────

func TestSliceO_EnsureIdentityCollectionsRefuseWithoutTenants(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("NewTestApp: %v", err)
	}
	t.Cleanup(app.Cleanup)
	if err := ensureTenantIdentitiesCollection(app); err == nil {
		t.Error("ensureTenantIdentitiesCollection without tenants must fail")
	}
	if err := ensureIdentityEventsCollection(app); err == nil {
		t.Error("ensureIdentityEventsCollection without tenants must fail")
	}
}

func TestSliceO_EnsureIdentityCollectionsRepairPublicRules(t *testing.T) {
	app := newIdentityApp(t)
	if err := ensureIdentityEventsCollection(app); err != nil {
		t.Fatalf("ensureIdentityEventsCollection: %v", err)
	}
	// Simulate a deployment where both collections were created with
	// empty-string (PUBLIC) rules: the next boot's ensure must repair
	// them to nil (superuser-only), or anyone could forge identity links
	// and bury audit rows through the generic records API.
	public := ""
	for _, name := range []string{identityCollection, identityEventCollection} {
		coll, err := app.FindCollectionByNameOrId(name)
		if err != nil {
			t.Fatalf("find %s: %v", name, err)
		}
		coll.ListRule = &public
		coll.CreateRule = &public
		if err := app.Save(coll); err != nil {
			t.Fatalf("corrupt %s rules: %v", name, err)
		}
	}
	if err := ensureTenantIdentitiesCollection(app); err != nil {
		t.Fatalf("re-ensure identities: %v", err)
	}
	if err := ensureIdentityEventsCollection(app); err != nil {
		t.Fatalf("re-ensure events: %v", err)
	}
	for _, name := range []string{identityCollection, identityEventCollection} {
		coll, err := app.FindCollectionByNameOrId(name)
		if err != nil {
			t.Fatalf("refetch %s: %v", name, err)
		}
		if coll.ListRule != nil || coll.ViewRule != nil || coll.CreateRule != nil ||
			coll.UpdateRule != nil || coll.DeleteRule != nil {
			t.Errorf("%s rules must be repaired to nil (superuser-only)", name)
		}
	}
}

// ── identities.go: missing collection / persistence failures ────────

func TestSliceO_IdentityLookupLinkAndResolveRefuseWithoutCollection(t *testing.T) {
	resetRateLimiters()
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("NewTestApp: %v", err)
	}
	t.Cleanup(app.Cleanup)
	if err := ensureCollections(app); err != nil {
		t.Fatalf("ensureCollections: %v", err)
	}
	if _, err := findIdentity(app, providerGoogle, "sub-x"); err == nil {
		t.Error("findIdentity without the collection must error, not report unlinked")
	}
	tenant, err := createTenantForEmail(app, "nocollection@example.com")
	if err != nil {
		t.Fatalf("createTenantForEmail: %v", err)
	}
	if _, err := linkIdentity(app, tenant.Id, providerGoogle, "sub-x", "nocollection@example.com"); err == nil {
		t.Error("linkIdentity without the collection must error")
	}
	if _, outcome, err := resolveIdentity(app, providerGoogle, "sub-x",
		"nocollection@example.com", true, ""); err == nil || outcome != "" {
		t.Errorf("resolveIdentity without the collection = (%q, %v), want an error and no outcome", outcome, err)
	}
}

func TestSliceO_IdentityAuditAndTouchFailuresAreBestEffort(t *testing.T) {
	app := newIdentityApp(t)
	if err := ensureIdentityEventsCollection(app); err != nil {
		t.Fatalf("ensureIdentityEventsCollection: %v", err)
	}
	// A subject past the field ceiling makes the audit save fail; the
	// write is best-effort, so this must neither panic nor record a row.
	recordIdentityEvent(app, providerGoogle, strings.Repeat("s", 256),
		"auditfail@example.com", IdentityCreated, "")
	rows, err := app.FindRecordsByFilter(identityEventCollection, "", "", 0, 0, nil)
	if err != nil {
		t.Fatalf("read audit rows: %v", err)
	}
	if len(rows) != 0 {
		t.Fatalf("failed audit save must leave no row, got %d", len(rows))
	}

	tenant, err := createTenantForEmail(app, "touchfail@example.com")
	if err != nil {
		t.Fatalf("createTenantForEmail: %v", err)
	}
	record, err := linkIdentity(app, tenant.Id, providerGoogle, "sub-touch-fail", "touchfail@example.com")
	if err != nil {
		t.Fatalf("linkIdentity: %v", err)
	}
	stamp := record.GetString("last_login")
	app.OnRecordUpdateExecute(identityCollection).BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced identity update failure")
	})
	touchIdentity(app, record)
	refetched, err := app.FindRecordById(identityCollection, record.Id)
	if err != nil {
		t.Fatalf("refetch identity: %v", err)
	}
	if refetched.GetString("last_login") != stamp {
		t.Errorf("last_login = %q, want unchanged %q after a failed touch",
			refetched.GetString("last_login"), stamp)
	}
}

func TestSliceO_LinkIdentitySaveFailureWithoutWinnerIsAnError(t *testing.T) {
	app := newIdentityApp(t)
	tenant, err := createTenantForEmail(app, "longsubject@example.com")
	if err != nil {
		t.Fatalf("createTenantForEmail: %v", err)
	}
	if _, err := linkIdentity(app, tenant.Id, providerGoogle,
		strings.Repeat("s", 256), "longsubject@example.com"); err == nil {
		t.Fatal("linkIdentity with an over-long subject must fail")
	}
	if rows := identityRows(t, app, providerGoogle, strings.Repeat("s", 256)); len(rows) != 0 {
		t.Errorf("no identity row may survive a failed link, got %d", len(rows))
	}
}

// ── identities.go: link failures inside each resolve branch ─────────

func TestSliceO_ResolveLinkFailuresAreErrorsInEveryBranch(t *testing.T) {
	longSubject := strings.Repeat("s", 256)

	t.Run("claimed tenant branch", func(t *testing.T) {
		app := newIdentityApp(t)
		tenant, err := createTenantForEmail(app, "claimed-fail@example.com")
		if err != nil {
			t.Fatalf("createTenantForEmail: %v", err)
		}
		got, outcome, err := resolveIdentity(app, providerGoogle, longSubject,
			"claimed-fail@example.com", true, tenant.Id)
		if err == nil || got != nil || outcome != "" {
			t.Fatalf("resolve = (%v, %q, %v), want nil tenant, no outcome, an error", got, outcome, err)
		}
	})

	t.Run("web existing-tenant branch", func(t *testing.T) {
		app := newIdentityApp(t)
		if _, err := createTenantForEmail(app, "web-fail@example.com"); err != nil {
			t.Fatalf("createTenantForEmail: %v", err)
		}
		got, outcome, err := resolveIdentity(app, providerGoogle, longSubject,
			"web-fail@example.com", true, "")
		if err == nil || got != nil || outcome != "" {
			t.Fatalf("resolve = (%v, %q, %v), want nil tenant, no outcome, an error", got, outcome, err)
		}
	})

	t.Run("web created-tenant branch", func(t *testing.T) {
		app := newIdentityApp(t)
		got, outcome, err := resolveIdentity(app, providerGoogle, longSubject,
			"created-fail@example.com", true, "")
		if err == nil || got != nil || outcome != "" {
			t.Fatalf("resolve = (%v, %q, %v), want nil tenant, no outcome, an error", got, outcome, err)
		}
		// The tenant row was created before the link failed; a retry with
		// a well-formed subject links it through the existing-tenant
		// branch instead of minting a second account.
		retry, outcome, err := resolveIdentity(app, providerGoogle, "sub-retry",
			"created-fail@example.com", true, "")
		if err != nil || outcome != IdentityLinked || retry == nil {
			t.Fatalf("retry = (%v, %q, %v), want linked", retry, outcome, err)
		}
	})
}

// armIdentityRace makes the next tenant_identities create lose a
// simulated unique-index race: a competing row for competitorTenantID is
// inserted first, then the original save is failed, exactly as the
// unique index would fail it.
func armIdentityRace(app *tests.TestApp, competitorTenantID, subject string) {
	done := false
	app.OnRecordCreateExecute(identityCollection).BindFunc(func(e *core.RecordEvent) error {
		if done {
			return e.Next()
		}
		done = true
		coll, err := app.FindCollectionByNameOrId(identityCollection)
		if err != nil {
			return err
		}
		winner := core.NewRecord(coll)
		winner.Set("tenant", competitorTenantID)
		winner.Set("provider", providerGoogle)
		winner.Set("subject", subject)
		winner.Set("email_at_provider", "winner@example.com")
		if err := app.Save(winner); err != nil {
			return err
		}
		return errors.New("simulated unique-index race")
	})
}

func TestSliceO_ResolveLinkRaceBoundElsewhereIsConflictInEveryBranch(t *testing.T) {
	t.Run("claimed tenant branch", func(t *testing.T) {
		app := newIdentityApp(t)
		claimed, err := createTenantForEmail(app, "race-claimed@example.com")
		if err != nil {
			t.Fatalf("create claimed: %v", err)
		}
		competitor, err := createTenantForEmail(app, "race-winner@example.com")
		if err != nil {
			t.Fatalf("create competitor: %v", err)
		}
		armIdentityRace(app, competitor.Id, "sub-race-claimed")
		got, outcome, err := resolveIdentity(app, providerGoogle, "sub-race-claimed",
			"race-claimed@example.com", true, claimed.Id)
		if err != nil || got != nil || outcome != IdentityConflict {
			t.Fatalf("resolve = (%v, %q, %v), want conflict with no tenant", got, outcome, err)
		}
		rows := identityRows(t, app, providerGoogle, "sub-race-claimed")
		if len(rows) != 1 || rows[0].GetString("tenant") != competitor.Id {
			t.Error("the identity must stay bound to the race winner")
		}
	})

	t.Run("web existing-tenant branch", func(t *testing.T) {
		app := newIdentityApp(t)
		if _, err := createTenantForEmail(app, "race-web@example.com"); err != nil {
			t.Fatalf("create existing: %v", err)
		}
		competitor, err := createTenantForEmail(app, "race-web-winner@example.com")
		if err != nil {
			t.Fatalf("create competitor: %v", err)
		}
		armIdentityRace(app, competitor.Id, "sub-race-web")
		got, outcome, err := resolveIdentity(app, providerGoogle, "sub-race-web",
			"race-web@example.com", true, "")
		if err != nil || got != nil || outcome != IdentityConflict {
			t.Fatalf("resolve = (%v, %q, %v), want conflict with no tenant", got, outcome, err)
		}
	})

	t.Run("web created-tenant branch", func(t *testing.T) {
		app := newIdentityApp(t)
		competitor, err := createTenantForEmail(app, "race-created-winner@example.com")
		if err != nil {
			t.Fatalf("create competitor: %v", err)
		}
		armIdentityRace(app, competitor.Id, "sub-race-created")
		got, outcome, err := resolveIdentity(app, providerGoogle, "sub-race-created",
			"race-created@example.com", true, "")
		if err != nil || got != nil || outcome != IdentityConflict {
			t.Fatalf("resolve = (%v, %q, %v), want conflict with no tenant", got, outcome, err)
		}
		rows := identityRows(t, app, providerGoogle, "sub-race-created")
		if len(rows) != 1 || rows[0].GetString("tenant") != competitor.Id {
			t.Error("the identity must stay bound to the race winner, never the just-created tenant")
		}
	})
}

func TestSliceO_ResolveCreateAndVerifyFailuresAreErrors(t *testing.T) {
	t.Run("tenant create fails", func(t *testing.T) {
		app := newIdentityApp(t)
		app.OnRecordCreateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced tenant create failure")
		})
		got, outcome, err := resolveIdentity(app, providerGoogle, "sub-create-fail",
			"create-fail@example.com", true, "")
		if err == nil || got != nil || outcome != "" {
			t.Fatalf("resolve = (%v, %q, %v), want an error and no outcome", got, outcome, err)
		}
		if rows := identityRows(t, app, providerGoogle, "sub-create-fail"); len(rows) != 0 {
			t.Error("no identity may be linked when tenant creation failed")
		}
	})

	t.Run("marking the created tenant verified fails", func(t *testing.T) {
		app := newIdentityApp(t)
		app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced tenant update failure")
		})
		got, outcome, err := resolveIdentity(app, providerGoogle, "sub-verify-fail",
			"verify-fail@example.com", true, "")
		if err == nil || got != nil || outcome != "" {
			t.Fatalf("resolve = (%v, %q, %v), want an error and no outcome", got, outcome, err)
		}
		if rows := identityRows(t, app, providerGoogle, "sub-verify-fail"); len(rows) != 0 {
			t.Error("no identity may be linked when verification could not be recorded")
		}
	})
}

func TestSliceO_ResolveMarkExistingTenantVerifiedFailureIsAnError(t *testing.T) {
	app := newIdentityApp(t)
	tenant, err := createTenantForEmail(app, "mark-fail@example.com")
	if err != nil {
		t.Fatalf("createTenantForEmail: %v", err)
	}
	if tenant.GetBool("email_verified") {
		t.Fatal("precondition: fresh tenant is unverified")
	}
	app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced tenant update failure")
	})
	got, outcome, err := resolveIdentity(app, providerGoogle, "sub-mark-fail",
		"mark-fail@example.com", true, "")
	if err == nil || got != nil || outcome != "" {
		t.Fatalf("resolve = (%v, %q, %v), want an error and no outcome", got, outcome, err)
	}
	if rows := identityRows(t, app, providerGoogle, "sub-mark-fail"); len(rows) != 0 {
		t.Error("no identity may be linked when verification could not be recorded")
	}
}

// ── identities_web.go ───────────────────────────────────────────────

func TestSliceO_WebIdentitiesListQueryFailureIs500(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	mine, token := seedDashboardTenant(t, app, "listfail@test.com")
	linkTestIdentity(t, app, mine, "sub-list-fail", "listfail@test.com")
	coll, err := app.FindCollectionByNameOrId(identityCollection)
	if err != nil {
		t.Fatalf("find identities collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("drop identities collection: %v", err)
	}
	rec := doJSON(mux, http.MethodGet, "/api/v1/web/identities", "Bearer "+token, "")
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("list with a broken store must be 500, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestSliceO_WebUnlinkEmptyIDAndDeleteFailure(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	mine, token := seedDashboardTenant(t, app, "unlinkfail@test.com")
	id := linkTestIdentity(t, app, mine, "sub-unlink-fail", "unlinkfail@test.com")

	req := httptest.NewRequest(http.MethodDelete, "/api/v1/web/identities/", nil)
	req.Header.Set("Authorization", "Bearer "+token)
	rec := httptest.NewRecorder()
	e := &core.RequestEvent{App: app}
	e.Request = req
	e.Response = rec
	if err := handleWebUnlinkIdentity(app)(e); err != nil {
		t.Fatalf("handler: %v", err)
	}
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("empty identity id must be 400, got %d: %s", rec.Code, rec.Body.String())
	}

	app.OnRecordDeleteExecute(identityCollection).BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced identity delete failure")
	})
	rec2 := doJSON(mux, http.MethodDelete, "/api/v1/web/identities/"+id, "Bearer "+token, "")
	if rec2.Code != http.StatusInternalServerError {
		t.Fatalf("delete failure must be 500, got %d: %s", rec2.Code, rec2.Body.String())
	}
	if _, err := app.FindRecordById(identityCollection, id); err != nil {
		t.Error("a failed unlink must leave the identity in place")
	}
}

// ── desktop_link_email.go: request refusals ─────────────────────────

func sliceOSetTenantStatus(t *testing.T, app *tests.TestApp, tenantID, status string) {
	t.Helper()
	rec, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("find tenant: %v", err)
	}
	rec.Set("status", status)
	if err := app.Save(rec); err != nil {
		t.Fatalf("set tenant status %q: %v", status, err)
	}
}

func TestSliceO_DesktopLinkEmailRequestRefusals(t *testing.T) {
	const email = "owner@example.com"
	body := `{"machine_id":"mach-1","email":"` + email + `"}`

	t.Run("malformed JSON", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey, "{")
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("malformed JSON must be 400, got %d: %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("non-active account", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		tenantID, apiKey := seedLinkDevice(t, app)
		sliceOSetTenantStatus(t, app, tenantID, "suspended")
		var sent string
		restore := stubOTPEmail(t, &sent)
		defer restore()
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey, body)
		if rec.Code != http.StatusForbidden {
			t.Fatalf("suspended account must be 403, got %d: %s", rec.Code, rec.Body.String())
		}
		if sent != "" {
			t.Error("no code may be mailed to a non-active account")
		}
	})

	t.Run("email delivery not configured", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		t.Setenv("OZ_SMTP_HOST", "   ")
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey, body)
		if rec.Code != http.StatusServiceUnavailable {
			t.Fatalf("unconfigured SMTP must be 503, got %d: %s", rec.Code, rec.Body.String())
		}
		if _, ok := webOtpStore.takeCodeFor(purposeLink, email); ok {
			t.Error("no code may be stored when delivery is not configured")
		}
	})

	t.Run("per-email budget exhausted", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		var sent string
		restore := stubOTPEmail(t, &sent)
		defer restore()
		for otpRequestLimiter.allow(email) {
		}
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey, body)
		if rec.Code != http.StatusTooManyRequests {
			t.Fatalf("exhausted request budget must be 429, got %d: %s", rec.Code, rec.Body.String())
		}
		if sent != "" {
			t.Error("no code may be mailed past the request budget")
		}
	})
}

func TestSliceO_DesktopLinkEmailRequestGenerationAndDeliveryFailures(t *testing.T) {
	const email = "owner@example.com"
	body := `{"machine_id":"mach-1","email":"` + email + `"}`

	t.Run("code generation failure stores nothing", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		var sent string
		restore := stubOTPEmail(t, &sent)
		defer restore()
		stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey, body)
		if rec.Code != http.StatusInternalServerError {
			t.Fatalf("dead CSPRNG must be 500, got %d: %s", rec.Code, rec.Body.String())
		}
		if sent != "" {
			t.Error("nothing may be mailed when code generation failed")
		}
		if _, ok := webOtpStore.takeCodeFor(purposeLink, email); ok {
			t.Error("no code may be stored when generation failed")
		}
	})

	t.Run("delivery failure deletes the stored code", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		t.Setenv("OZ_SMTP_HOST", "test.local")
		orig := sendOTPEmail
		sendOTPEmail = func(to, code string) error { return errors.New("relay refused") }
		t.Cleanup(func() { sendOTPEmail = orig })
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey, body)
		if rec.Code != http.StatusInternalServerError {
			t.Fatalf("delivery failure must be 500, got %d: %s", rec.Code, rec.Body.String())
		}
		if _, ok := webOtpStore.takeCodeFor(purposeLink, email); ok {
			t.Error("an undelivered code must be deleted, not left spendable")
		}
	})
}

// ── desktop_link_email.go: consume refusals ─────────────────────────

func sliceORequestLinkCode(t *testing.T, mux http.Handler, apiKey string) string {
	t.Helper()
	var sent string
	restore := stubOTPEmail(t, &sent)
	defer restore()
	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey,
		`{"machine_id":"mach-1","email":"owner@example.com"}`)
	if rec.Code != http.StatusOK || sent == "" {
		t.Fatalf("request link code: %d %s", rec.Code, rec.Body.String())
	}
	return sent
}

func TestSliceO_DesktopLinkEmailConsumeRefusals(t *testing.T) {
	const email = "owner@example.com"

	t.Run("malformed JSON and missing credentials", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume",
			"Bearer "+apiKey, "{"); rec.Code != http.StatusBadRequest {
			t.Fatalf("malformed JSON must be 400, got %d", rec.Code)
		}
		if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume",
			"", `{"machine_id":"mach-1","code":"123456"}`); rec.Code != http.StatusUnauthorized {
			t.Fatalf("missing device credentials must be 401, got %d", rec.Code)
		}
	})

	t.Run("shared lockout refuses without consuming the code", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		code := sliceORequestLinkCode(t, mux, apiKey)
		loginLockoutTrackerInst.mu.Lock()
		loginLockoutTrackerInst.entries[loginLockoutKey(email)] = &loginFailures{
			count: 5, lastAttempt: time.Now(), lockoutUntil: time.Now().Add(time.Minute),
		}
		loginLockoutTrackerInst.mu.Unlock()
		body := `{"machine_id":"mach-1","code":"` + code + `"}`
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume", "Bearer "+apiKey, body)
		if rec.Code != http.StatusTooManyRequests {
			t.Fatalf("locked account must be 429 even with the right code, got %d: %s",
				rec.Code, rec.Body.String())
		}
		if !strings.Contains(rec.Body.String(), "retry_after") {
			t.Errorf("lockout refusal must carry retry_after: %s", rec.Body.String())
		}
		clearLoginLockout(email)
		if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume",
			"Bearer "+apiKey, body); rec.Code != http.StatusOK {
			t.Fatalf("consume after cooldown: %d %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("verify budget exhausted without consuming the code", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		_, apiKey := seedLinkDevice(t, app)
		code := sliceORequestLinkCode(t, mux, apiKey)
		for otpVerifyLimiter.allow(email) {
		}
		body := `{"machine_id":"mach-1","code":"` + code + `"}`
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume", "Bearer "+apiKey, body)
		if rec.Code != http.StatusTooManyRequests {
			t.Fatalf("exhausted verify budget must be 429, got %d: %s", rec.Code, rec.Body.String())
		}
		otpVerifyLimiter.mu.Lock()
		otpVerifyLimiter.entries = make(map[string]*windowEntry)
		otpVerifyLimiter.mu.Unlock()
		clearLoginLockout(email)
		if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume",
			"Bearer "+apiKey, body); rec.Code != http.StatusOK {
			t.Fatalf("consume after budget reset: %d %s", rec.Code, rec.Body.String())
		}
	})

	t.Run("marking verified fails", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		tenantID, apiKey := seedLinkDevice(t, app)
		code := sliceORequestLinkCode(t, mux, apiKey)
		app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced tenant update failure")
		})
		body := `{"machine_id":"mach-1","code":"` + code + `"}`
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume", "Bearer "+apiKey, body)
		if rec.Code != http.StatusInternalServerError {
			t.Fatalf("verified-marking failure must be 500, got %d: %s", rec.Code, rec.Body.String())
		}
		if tenantHasVerifiedEmail(t, app, tenantID) {
			t.Error("the account must not read verified after a failed marking")
		}
		clearLoginLockout(email)
		if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume",
			"Bearer "+apiKey, body); rec.Code != http.StatusBadRequest {
			t.Fatalf("replayed code after failure must be 400, got %d", rec.Code)
		}
	})

	t.Run("account suspended between request and consume", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		tenantID, apiKey := seedLinkDevice(t, app)
		code := sliceORequestLinkCode(t, mux, apiKey)
		sliceOSetTenantStatus(t, app, tenantID, "suspended")
		body := `{"machine_id":"mach-1","code":"` + code + `"}`
		rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume", "Bearer "+apiKey, body)
		if rec.Code != http.StatusForbidden {
			t.Fatalf("suspended account must not earn a terminal credential, got %d: %s",
				rec.Code, rec.Body.String())
		}
		if tenantHasVerifiedEmail(t, app, tenantID) {
			t.Error("a suspended account must not be marked verified")
		}
		sliceOSetTenantStatus(t, app, tenantID, "active")
		if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume",
			"Bearer "+apiKey, body); rec.Code != http.StatusOK {
			t.Fatalf("consume after reactivation: %d %s", rec.Code, rec.Body.String())
		}
	})
}

// ── attest.go ───────────────────────────────────────────────────────

func sliceOResetAttestLimiter() {
	attestLimiter.mu.Lock()
	attestLimiter.buckets = make(map[string]*tokenBucket)
	attestLimiter.mu.Unlock()
}

func sliceOAttestMux(t *testing.T) http.Handler {
	t.Helper()
	resetRateLimiters()
	app, se := setupDirectApp(t)
	t.Cleanup(app.Cleanup)
	se.Router.POST("/api/v1/license/attest", handleAttest(app))
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux: %v", err)
	}
	sliceOResetAttestLimiter()
	t.Cleanup(sliceOResetAttestLimiter)
	return mux
}

func sliceOAttest(t *testing.T, mux http.Handler, ip, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/license/attest", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	req.RemoteAddr = ip + ":1234"
	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, req)
	return rec
}

func TestSliceO_AttestMalformedProbingConsumesBudget(t *testing.T) {
	mux := sliceOAttestMux(t)
	const ip = "10.99.99.201"
	for name, body := range map[string]string{
		"malformed JSON":   "{",
		"invalid nonce":    `{"nonce":"short"}`,
		"nonce with space": `{"nonce":"abcdefghijklm nop"}`,
		"oversized body":   strings.Repeat("x", webMaxBodyBytes+1),
	} {
		rec := sliceOAttest(t, mux, ip, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s: got %d, want 400: %s", name, rec.Code, rec.Body.String())
		}
		if strings.Contains(rec.Body.String(), "signature") {
			t.Errorf("%s: a refusal must never carry a signature", name)
		}
	}
	attestLimiter.mu.Lock()
	bucket := attestLimiter.buckets[ip]
	attestLimiter.mu.Unlock()
	if bucket == nil {
		t.Fatal("malformed probing must create and drain the caller's bucket")
	}
	if want := attestMaxPerHr - 4; bucket.tokens != want {
		t.Errorf("bucket tokens = %d, want %d (one per refused probe)", bucket.tokens, want)
	}
}

func TestSliceO_AttestRateLimitIsPerIP(t *testing.T) {
	mux := sliceOAttestMux(t)
	const drained = "10.99.99.202"
	for attestLimiter.allow(drained) {
	}
	rec := sliceOAttest(t, mux, drained, `{"nonce":"abcdefghijklmnop"}`)
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("exhausted attest budget must be 429, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signature") {
		t.Error("a rate-limited refusal must not carry a signature")
	}
	rec = sliceOAttest(t, mux, "10.99.99.203", `{"nonce":"abcdefghijklmnop"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("a fresh IP must still attest, got %d: %s", rec.Code, rec.Body.String())
	}
}

func TestSliceO_AttestSigningFailureIs500NotAPanic(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	t.Cleanup(app.Cleanup)
	sliceOResetAttestLimiter()
	t.Cleanup(sliceOResetAttestLimiter)
	previous := privateKey
	privateKey = nil
	t.Cleanup(func() { privateKey = previous })
	// Drive the handler directly, without the router panic-recovery
	// middleware: a missing signing key must fail closed in the handler
	// itself, not by panicking into the recovery layer.
	req := httptest.NewRequest(http.MethodPost, "/api/v1/license/attest",
		strings.NewReader("{\"nonce\":\"abcdefghijklmnop\"}"))
	req.Header.Set("Content-Type", "application/json")
	req.RemoteAddr = "10.99.99.204:1234"
	rec := httptest.NewRecorder()
	e := &core.RequestEvent{App: app}
	e.Request = req
	e.Response = rec
	if err := handleAttest(app)(e); err != nil {
		t.Fatalf("handler: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("missing signing key must be 500, got %d: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "signature") {
		t.Error("a signing failure must not carry a signature")
	}
}

// ── api_key.go remainder ────────────────────────────────────────────

func TestSliceO_APIKeyHashAndVerifyRefusals(t *testing.T) {
	hash, lookup, err := hashAPIKey(strings.Repeat("k", 73))
	if err == nil || hash != "" || lookup != "" {
		t.Fatalf("hashAPIKey(73 bytes) = (%q, %q, %v), want empty values and an error", hash, lookup, err)
	}
	if verifyAPIKey("", "") {
		t.Error("an empty stored key must never verify, even against an empty presentation")
	}
	if verifyAPIKey("", "anything") {
		t.Error("an empty stored key must never verify")
	}
	if verifyAPIKey("$2a$not-a-real-bcrypt-hash", "anything") {
		t.Error("a malformed bcrypt hash must never verify")
	}
	for stored, want := range map[string]bool{
		"$2a$10$abcdefghijklmnopqrstuu": true,
		"$2b$10$abcdefghijklmnopqrstuu": true,
		"$2y$10$abcdefghijklmnopqrstuu": true,
		"$2x$10$abcdefghijklmnopqrstuu": false,
		"$2A$10$abcdefghijklmnopqrstuu": false,
		"plaintext-key":                 false,
		"":                              false,
	} {
		if got := isBcryptHash(stored); got != want {
			t.Errorf("isBcryptHash(%q) = %v, want %v", stored, got, want)
		}
	}
}

func sliceORawTenant(t *testing.T, app *tests.TestApp, id, apiKey, lookup string) *core.Record {
	t.Helper()
	col, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("id", id)
	rec.Set("email", id+"@example.com")
	rec.Set("phone", "-")
	rec.Set("api_key", apiKey)
	if lookup != "" {
		rec.Set("api_key_lookup", lookup)
	}
	rec.Set("status", "active")
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed raw tenant %s: %v", id, err)
	}
	return rec
}

func TestSliceO_FindTenantByAPIKeyLookupMatchButVerifyFails(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	otherHash, _, err := hashAPIKey("some-other-key-0001")
	if err != nil {
		t.Fatalf("hashAPIKey: %v", err)
	}
	sliceORawTenant(t, app, "lookupcorrupt01", otherHash, apiKeyLookup("presented-key-001"))
	sliceORawTenant(t, app, "legacyplain0002", "presented-key-001", "")
	if rec, err := findTenantByAPIKey(app, "presented-key-001"); !errors.Is(err, errTenantNotFound) || rec != nil {
		t.Fatalf("find = (%v, %v), want errTenantNotFound and no tenant", rec, err)
	}
}

func TestSliceO_FindTenantByAPIKeyWithoutTenantsCollection(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("NewTestApp: %v", err)
	}
	t.Cleanup(app.Cleanup)
	if _, err := findTenantByAPIKey(app, "any-key-00000001"); err == nil ||
		errors.Is(err, errTenantNotFound) {
		t.Fatalf("find without tenants = %v, want a non-errTenantNotFound error", err)
	}
}

func TestSliceO_FindTenantByAPIKeySlowScanSkipsUnusableRows(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	empty := sliceORawTenant(t, app, "aaaemptykey0001", "placeholder-key-1", "")
	if _, err := app.DB().NewQuery(
		"UPDATE tenants SET api_key = '' WHERE id = {:id}",
	).Bind(map[string]any{"id": empty.Id}).Execute(); err != nil {
		t.Fatalf("blank the stored key: %v", err)
	}
	otherHash, _, err := hashAPIKey("not-the-presented-key")
	if err != nil {
		t.Fatalf("hashAPIKey: %v", err)
	}
	sliceORawTenant(t, app, "bbbhashedkey001", otherHash, "")
	sliceORawTenant(t, app, "ccclegacykey001", "legacy-presented-1", "")

	if rec, err := findTenantByAPIKey(app, ""); !errors.Is(err, errTenantNotFound) || rec != nil {
		t.Fatalf("empty presented key = (%v, %v), want errTenantNotFound", rec, err)
	}
	rec, err := findTenantByAPIKey(app, "legacy-presented-1")
	if err != nil || rec == nil || rec.Id != "ccclegacykey001" {
		t.Fatalf("find = (%v, %v), want the legacy tenant", rec, err)
	}
}

func TestSliceO_FindTenantByAPIKeyMigrationFailureStillAuthenticates(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	sliceORawTenant(t, app, "migratefail0001", "migrate-fail-key1", "")
	app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced tenant update failure")
	})
	rec, err := findTenantByAPIKey(app, "migrate-fail-key1")
	if err != nil || rec == nil || rec.Id != "migratefail0001" {
		t.Fatalf("find = (%v, %v), want the legacy tenant despite the failed migration", rec, err)
	}
	stored, err := app.FindRecordById("tenants", "migratefail0001")
	if err != nil {
		t.Fatalf("refetch: %v", err)
	}
	if stored.GetString("api_key") != "migrate-fail-key1" || stored.GetString("api_key_lookup") != "" {
		t.Error("a failed migration must leave the row untouched for the next attempt")
	}
}

func TestSliceO_MigrateTenantAPIKeyRefusesOverLongKey(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	rec := sliceORawTenant(t, app, "migratelong0001", "short-legacy-key1", "")
	long := strings.Repeat("k", 73)
	if err := migrateTenantAPIKey(app, rec, long, apiKeyLookup(long)); err == nil {
		t.Fatal("migrating an over-long key must fail at bcrypt, not store a truncation")
	}
	stored, err := app.FindRecordById("tenants", "migratelong0001")
	if err != nil {
		t.Fatalf("refetch: %v", err)
	}
	if stored.GetString("api_key") != "short-legacy-key1" {
		t.Error("a refused migration must leave the stored key unchanged")
	}
}
