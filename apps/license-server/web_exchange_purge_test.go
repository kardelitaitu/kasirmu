package main

// Pending exchange codes must die with the credential events that kill
// sessions: admin revoke, admin email rename, password reset, and
// password change (except the surviving session's own codes). Consume
// already refuses non-active tenants and dead origins, but an
// empty-origin Google code resurrects if the tenant is reactivated
// inside its 30s TTL unless the code itself is purged.

import (
	"net/http"
	"sync"
	"testing"
	"time"
)

func mintPurgeCode(t *testing.T, tenantID, originHash string) string {
	t.Helper()
	now := time.Now()
	code, err := webExchangeStore.mint(tenantID, originHash, now, now.Add(time.Hour))
	if err != nil {
		t.Fatalf("mint exchange code: %v", err)
	}
	return code
}

func TestExchangeStoreDeleteForTenant_OtherTenantUntouched(t *testing.T) {
	resetRateLimiters()
	bound := mintPurgeCode(t, "tenant-a", "origin-a")
	emptyOrigin := mintPurgeCode(t, "tenant-a", "")
	foreign := mintPurgeCode(t, "tenant-b", "origin-b")

	if n := webExchangeStore.deleteForTenant(""); n != 0 {
		t.Errorf("deleteForTenant(\"\") = %d, want 0 no-op", n)
	}
	if webExchangeStore.peek(emptyOrigin) == nil {
		t.Fatal("empty-tenant purge must not delete empty-origin codes")
	}
	if n := webExchangeStore.deleteForTenant("tenant-a"); n != 2 {
		t.Errorf("deleteForTenant(tenant-a) = %d, want 2", n)
	}
	if webExchangeStore.peek(bound) != nil || webExchangeStore.peek(emptyOrigin) != nil {
		t.Error("purged tenant codes must be gone")
	}
	if entry := webExchangeStore.consume(foreign); entry == nil || entry.tenantID != "tenant-b" {
		t.Errorf("foreign code must survive and consume for tenant-b, got %+v", entry)
	}
	if n := webExchangeStore.deleteForTenant("tenant-a"); n != 0 {
		t.Errorf("second purge = %d, want 0", n)
	}
}

func TestExchangeStoreDeleteForTenantExcept_KeepsSurvivingOriginOnly(t *testing.T) {
	resetRateLimiters()
	keep := mintPurgeCode(t, "tenant-a", "origin-keep")
	other := mintPurgeCode(t, "tenant-a", "origin-other")
	emptyOrigin := mintPurgeCode(t, "tenant-a", "")
	foreign := mintPurgeCode(t, "tenant-b", "origin-other")

	if n := webExchangeStore.deleteForTenantExcept("tenant-a", "origin-keep"); n != 2 {
		t.Errorf("deleteForTenantExcept = %d, want 2", n)
	}
	if webExchangeStore.peek(keep) == nil {
		t.Error("surviving session's code must be kept")
	}
	if webExchangeStore.peek(other) != nil || webExchangeStore.peek(emptyOrigin) != nil {
		t.Error("other-origin and empty-origin codes must be purged")
	}
	if webExchangeStore.peek(foreign) == nil {
		t.Error("foreign tenant code must be untouched")
	}
}

func TestExchangeStoreDeleteForTenant_RaceWithConsumeExactlyOneWinner(t *testing.T) {
	resetRateLimiters()
	const n = 32
	codes := make([]string, n)
	for i := range codes {
		codes[i] = mintPurgeCode(t, "tenant-race", "origin-race")
	}
	foreign := mintPurgeCode(t, "tenant-b", "origin-b")

	consumed := make([]bool, n)
	start := make(chan struct{})
	var wg sync.WaitGroup
	for i, code := range codes {
		wg.Add(1)
		go func(i int, code string) {
			defer wg.Done()
			<-start
			consumed[i] = webExchangeStore.consume(code) != nil
		}(i, code)
	}
	purged := make(chan int, 1)
	go func() {
		<-start
		purged <- webExchangeStore.deleteForTenant("tenant-race")
	}()
	close(start)
	wg.Wait()

	wins := 0
	for _, ok := range consumed {
		if ok {
			wins++
		}
	}
	if got := <-purged; wins+got != n {
		t.Errorf("consume wins %d + purged %d = %d, want exactly %d", wins, got, wins+got, n)
	}
	if webExchangeStore.peek(foreign) == nil {
		t.Error("foreign code must survive the race")
	}
}

func TestAdminRevoke_PurgesExchangeCodesNoResurrection(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "purge-revoke@test.com")
	foreignID, _ := seedDashboardTenant(t, app, "purge-foreign@test.com")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	bound := mintPurgeCode(t, tenantID, hashWebToken("test-session-token"))
	emptyOrigin := mintPurgeCode(t, tenantID, "")
	foreign := mintPurgeCode(t, foreignID, "")

	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenantID+"/revoke",
		"Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("revoke: %d %s", rec.Code, rec.Body.String())
	}
	if webExchangeStore.peek(bound) != nil || webExchangeStore.peek(emptyOrigin) != nil {
		t.Fatal("revoke must purge pending exchange codes")
	}
	// Reactivation inside the TTL must not resurrect the codes.
	rec = doJSON(mux, http.MethodPost, "/api/v1/admin/tenants/"+tenantID+"/activate",
		"Bearer secret-admin-key", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("activate: %d %s", rec.Code, rec.Body.String())
	}
	if webExchangeStore.consume(emptyOrigin) != nil {
		t.Error("empty-origin code resurrected after reactivation")
	}
	if webExchangeStore.peek(foreign) == nil {
		t.Error("foreign tenant code must be untouched")
	}
}

func TestAdminEmailRename_PurgesExchangeCodesPhoneOnlyDoesNot(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenant := seedLifecycleTenant(t, app, "purge-old@test.com", "active")
	foreign := seedLifecycleTenant(t, app, "purge-foreign2@test.com", "active")
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	t.Setenv("OZ_ADMIN_EMAIL", lifecycleNonAdminEmail)

	emptyOrigin := mintPurgeCode(t, tenant.Id, "")
	foreignCode := mintPurgeCode(t, foreign.Id, "")

	// Phone-only PATCH is not a credential event: code survives.
	rec := doJSON(mux, http.MethodPatch, "/api/v1/admin/tenants/"+tenant.Id,
		lifecycleAdminKey, `{"phone":"+62 811-2222"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("phone patch: %d %s", rec.Code, rec.Body.String())
	}
	if webExchangeStore.peek(emptyOrigin) == nil {
		t.Fatal("phone-only patch must not purge exchange codes")
	}

	rec = doJSON(mux, http.MethodPatch, "/api/v1/admin/tenants/"+tenant.Id,
		lifecycleAdminKey, `{"email":"purge-new@test.com"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("email patch: %d %s", rec.Code, rec.Body.String())
	}
	if webExchangeStore.peek(emptyOrigin) != nil {
		t.Error("email rename must purge pending exchange codes")
	}
	if webExchangeStore.peek(foreignCode) == nil {
		t.Error("foreign tenant code must be untouched")
	}
}

func TestPasswordReset_PurgesExchangeCodes(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "1")
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenantWithPassword(t, app, "purgereset00001", "purgereset00001", "OldPassw0rd!")
	seedTenantWithPassword(t, app, "purgereset00002", "purgereset00002", "OldPassw0rd!")
	webOtpStore.createSession(hashWebToken("purge-prior"), "purgereset00001")

	bound := mintPurgeCode(t, "purgereset00001", hashWebToken("purge-prior"))
	emptyOrigin := mintPurgeCode(t, "purgereset00001", "")
	foreign := mintPurgeCode(t, "purgereset00002", "")

	webOtpStore.storeCode("purgereset00001@example.com", hashOtpCode("123456"))
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/reset-password",
		`{"email":"purgereset00001@example.com","code":"123456","password":"NewPassw0rd!2"}`,
		"http://localhost:4321", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("reset-password: %d %s", rec.Code, rec.Body.String())
	}
	if webExchangeStore.peek(bound) != nil || webExchangeStore.peek(emptyOrigin) != nil {
		t.Error("password reset must purge pre-reset exchange codes")
	}
	if webExchangeStore.peek(foreign) == nil {
		t.Error("foreign tenant code must be untouched")
	}
}

func TestSetPassword_PurgesExchangeCodesExceptSurvivingSession(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenantWithPassword(t, app, "purgeset0000001", "purgeset0000001", "CurrentPw!123")
	seedTenantWithPassword(t, app, "purgeset0000002", "purgeset0000002", "CurrentPw!123")
	webOtpStore.createSession(hashWebToken("purge-current"), "purgeset0000001")
	webOtpStore.createSession(hashWebToken("purge-other"), "purgeset0000001")

	keep := mintPurgeCode(t, "purgeset0000001", hashWebToken("purge-current"))
	other := mintPurgeCode(t, "purgeset0000001", hashWebToken("purge-other"))
	emptyOrigin := mintPurgeCode(t, "purgeset0000001", "")
	foreign := mintPurgeCode(t, "purgeset0000002", "")

	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/set-password",
		`{"password":"RotatedPw!456"}`, "http://localhost:4321", "Bearer purge-current")
	if rec.Code != http.StatusOK {
		t.Fatalf("set-password: %d %s", rec.Code, rec.Body.String())
	}
	if webExchangeStore.peek(keep) == nil {
		t.Error("surviving session's exchange code must be kept")
	}
	if webExchangeStore.peek(other) != nil || webExchangeStore.peek(emptyOrigin) != nil {
		t.Error("other-session and empty-origin codes must be purged on password change")
	}
	if webExchangeStore.peek(foreign) == nil {
		t.Error("foreign tenant code must be untouched")
	}
}
