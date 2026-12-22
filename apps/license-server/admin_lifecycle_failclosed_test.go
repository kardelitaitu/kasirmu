package main

// Fault-injection tests for the tenant lifecycle admin endpoints.
//
// The handlers look up related rows (email collisions, active subscriptions,
// the devices/subscriptions/keys to cascade) before writing. A failed lookup
// must never be read as "none found": each test wraps the real test app so a
// named collection query fails (or a delete of a named collection fails) and
// asserts that the request answers 500, writes nothing, and — for the cascade
// delete — rolls the whole transaction back.

import (
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/pocketbase/dbx"
	"github.com/pocketbase/pocketbase/core"
)

// errInjectedFault stands in for a database failure in the wrapped app.
var errInjectedFault = errors.New("injected fault")

// collectionName resolves a FindRecordsByFilter / Delete target to its name.
func collectionName(target any) string {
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

// faultApp wraps a core.App and fails one named collection's queries and/or
// deletes. RunInTransaction rewraps the transactional app so the fault also
// applies to calls the handler makes inside a transaction.
type faultApp struct {
	core.App
	failQuery  string
	failDelete string
}

func (a *faultApp) wrap(txApp core.App) *faultApp {
	return &faultApp{App: txApp, failQuery: a.failQuery, failDelete: a.failDelete}
}

func (a *faultApp) FindRecordsByFilter(
	collectionModelOrIdentifier any,
	filter string,
	sort string,
	limit int,
	offset int,
	params ...dbx.Params,
) ([]*core.Record, error) {
	if a.failQuery != "" && collectionName(collectionModelOrIdentifier) == a.failQuery {
		return nil, errInjectedFault
	}
	return a.App.FindRecordsByFilter(collectionModelOrIdentifier, filter, sort, limit, offset, params...)
}

func (a *faultApp) Delete(model core.Model) error {
	if a.failDelete != "" {
		if rec, ok := model.(*core.Record); ok && rec != nil && rec.Collection() != nil && rec.Collection().Name == a.failDelete {
			return errInjectedFault
		}
	}
	return a.App.Delete(model)
}

func (a *faultApp) RunInTransaction(fn func(txApp core.App) error) error {
	return a.App.RunInTransaction(func(txApp core.App) error {
		return fn(a.wrap(txApp))
	})
}

// requestEvent builds a RequestEvent routed-style: the {id} path value is set
// by hand and the response recorder is wired to Event.Response.
func requestEvent(app core.App, method, pathValueID, body string, rec *httptest.ResponseRecorder) *core.RequestEvent {
	req := httptest.NewRequest(method, "/api/v1/admin/tenants/"+pathValueID, strings.NewReader(body))
	req.SetPathValue("id", pathValueID)
	req.Header.Set("Authorization", lifecycleAdminKey)
	req.Header.Set("Content-Type", "application/json")
	e := &core.RequestEvent{App: app}
	e.Request = req
	e.Response = rec
	return e
}

func TestAdminUpdateTenant_EmailLookupFailureIs500AndWritesNothing(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "keep@test.com", "active")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	rec := httptest.NewRecorder()
	e := requestEvent(
		&faultApp{App: app, failQuery: "tenants"},
		http.MethodPatch, tenant.Id, `{"email":"cannot-check@test.com"}`, rec,
	)
	_ = handleAdminUpdateTenant(e.App)(e)

	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 when the duplicate-email lookup fails, got %d: %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &body)
	if body["error"] != "failed to check email uniqueness" {
		t.Errorf("unexpected error body: %s", rec.Body.String())
	}
	after, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		t.Fatalf("tenant disappeared: %v", err)
	}
	if got := after.GetString("email"); got != "keep@test.com" {
		t.Errorf("email changed on a failed uniqueness lookup: %q", got)
	}
}

func TestAdminGrantSubscription_ActiveLookupFailureIs500AndWritesNothing(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "grantfail@test.com", "revoked")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	rec := httptest.NewRecorder()
	e := requestEvent(
		&faultApp{App: app, failQuery: "subscriptions"},
		http.MethodPost, tenant.Id, `{"tier_key":"pro","months":6,"reason":"transfer payment"}`, rec,
	)
	_ = handleAdminGrantSubscription(e.App)(e)

	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 when the active-subscription lookup fails, got %d: %s", rec.Code, rec.Body.String())
	}
	var body map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &body)
	if body["error"] != "failed to check for an active subscription" {
		t.Errorf("unexpected error body: %s", rec.Body.String())
	}
	if sub := findSubFor(t, app, tenant.Id); sub != nil {
		t.Errorf("a subscription was created despite the failed lookup: %s", sub.Id)
	}
	after, _ := app.FindRecordById("tenants", tenant.Id)
	if got := after.GetString("status"); got != "revoked" {
		t.Errorf("tenant status changed on a failed lookup: %q", got)
	}
}

func TestAdminDeleteTenant_CascadeQueryFailureRollsBack(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, token := seedDashboardTenant(t, app, "delfail@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	rec := httptest.NewRecorder()
	e := requestEvent(
		&faultApp{App: app, failQuery: "tenant_machines"},
		http.MethodDelete, tenantID, `{"confirm_email":"delfail@test.com","reason":"cleanup"}`, rec,
	)
	_ = handleAdminDeleteTenant(e.App)(e)

	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 when the device cascade query fails, got %d: %s", rec.Code, rec.Body.String())
	}
	if _, err := app.FindRecordById("tenants", tenantID); err != nil {
		t.Errorf("tenant must survive a rolled-back cascade delete: %v", err)
	}
	machines, _ := app.FindRecordsByFilter("tenant_machines", "tenant_id = {:tid}", "", 0, 0, map[string]any{"tid": tenantID})
	if len(machines) != 1 {
		t.Errorf("expected the device row to survive the rollback, got %d", len(machines))
	}
	if webOtpStore.getSession(hashWebToken(token)) != tenantID {
		t.Error("web sessions must not be dropped when the cascade rolled back")
	}
}

func TestAdminDeleteTenant_CascadeChildDeleteFailureRollsBackWholeCascade(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "delrollback@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	// The machine delete succeeds first, then the subscription delete fails.
	// The transaction must undo the machine delete and keep the tenant.
	rec := httptest.NewRecorder()
	e := requestEvent(
		&faultApp{App: app, failDelete: "subscriptions"},
		http.MethodDelete, tenantID, `{"confirm_email":"delrollback@test.com","reason":"cleanup"}`, rec,
	)
	_ = handleAdminDeleteTenant(e.App)(e)

	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 when a cascade child delete fails, got %d: %s", rec.Code, rec.Body.String())
	}
	if _, err := app.FindRecordById("tenants", tenantID); err != nil {
		t.Errorf("tenant must survive a rolled-back cascade delete: %v", err)
	}
	machines, _ := app.FindRecordsByFilter("tenant_machines", "tenant_id = {:tid}", "", 0, 0, map[string]any{"tid": tenantID})
	if len(machines) != 1 {
		t.Errorf("the earlier device delete must be rolled back, got %d machines", len(machines))
	}
	if findSubFor(t, app, tenantID) == nil {
		t.Error("the subscription must survive the rollback")
	}
}
