package main

// Tenant-active gate on the web Google callback: a suspended/revoked
// account must be refused BEFORE resolveIdentity, so it gains no
// identity link, no email-verified flip (which clears password_hash),
// no last_login touch, and no exchange code. Desktop link already
// refuses this way; these tests pin the web door to the same shape.

import (
	"net/http"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

func exchangeEntryCount() int {
	webExchangeStore.mu.Lock()
	defer webExchangeStore.mu.Unlock()
	return len(webExchangeStore.entries)
}

func oauthCallbackFreshState(t *testing.T, mux http.Handler) (location string) {
	t.Helper()
	state, verifier, _, err := newOAuthState()
	if err != nil {
		t.Fatalf("newOAuthState: %v", err)
	}
	rec := oauthCallbackRequest(t, mux, state, verifier, "/en/pricing")
	if rec.Code != http.StatusFound {
		t.Fatalf("callback: got %d %s, want 302", rec.Code, rec.Body.String())
	}
	return rec.Header().Get("Location")
}

func TestOAuthCallback_RefusesNonActiveEmailTenantWithoutSideEffects(t *testing.T) {
	for _, status := range []string{"suspended", "revoked"} {
		t.Run(status, func(t *testing.T) {
			t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
			t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
			t.Setenv("OZ_WEB_SITE_URL", "https://kasir.mu")
			restore := fakeGoogleToken(t, validClaims("client-abc"))
			defer restore()
			app, mux := dashboardMux(t)
			defer app.Cleanup()
			tenantID, _ := seedDashboardTenant(t, app, "owner@example.com")
			tenant, err := app.FindRecordById("tenants", tenantID)
			if err != nil {
				t.Fatalf("load tenant: %v", err)
			}
			tenant.Set("email_verified", false)
			tenant.Set("password_hash", "sentinel-hash")
			if err := app.Save(tenant); err != nil {
				t.Fatalf("seed tenant fields: %v", err)
			}
			setLinkTenantStatus(t, app, tenantID, status)

			before := exchangeEntryCount()
			location := oauthCallbackFreshState(t, mux)
			if !strings.Contains(location, "/en/login?oauth=account_not_active") {
				t.Fatalf("Location = %q, want login carrying account_not_active", location)
			}
			if strings.Contains(location, "code=") {
				t.Errorf("refused callback must mint no code: %q", location)
			}
			if n := exchangeEntryCount(); n != before {
				t.Errorf("exchange entries %d -> %d, want unchanged", before, n)
			}
			if rows := identityRows(t, app, providerGoogle, "1234567890"); len(rows) != 0 {
				t.Errorf("non-active tenant gained %d identity row(s), want 0", len(rows))
			}
			after, err := app.FindRecordById("tenants", tenantID)
			if err != nil {
				t.Fatalf("reload tenant: %v", err)
			}
			if after.GetBool("email_verified") {
				t.Error("refusal must not flip email_verified")
			}
			if got := after.GetString("password_hash"); got != "sentinel-hash" {
				t.Errorf("password_hash = %q, want sentinel-hash untouched", got)
			}

			// Reactivation leaves no half-linked poison: the same
			// identity now completes and links exactly once.
			setLinkTenantStatus(t, app, tenantID, "active")
			location = oauthCallbackFreshState(t, mux)
			if !strings.Contains(location, "code=") {
				t.Fatalf("reactivated callback Location = %q, want a code", location)
			}
			if rows := identityRows(t, app, providerGoogle, "1234567890"); len(rows) != 1 {
				t.Errorf("identity rows after reactivation = %d, want 1", len(rows))
			}
		})
	}
}

func TestOAuthCallback_RefusesNonActiveBoundIdentityWithoutTouch(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	claims := validClaims("client-abc")
	claims["email_verified"] = false // bound branch precedes unverified refusal
	restore := fakeGoogleToken(t, claims)
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "owner@example.com")
	if _, err := linkIdentity(app, tenantID, providerGoogle, "1234567890", "owner@example.com"); err != nil {
		t.Fatalf("linkIdentity: %v", err)
	}
	rows := identityRows(t, app, providerGoogle, "1234567890")
	if len(rows) != 1 {
		t.Fatalf("identity rows = %d, want 1", len(rows))
	}
	const sentinel = "2020-01-02T03:04:05Z"
	rows[0].Set("last_login", sentinel)
	if err := app.Save(rows[0]); err != nil {
		t.Fatalf("seed last_login: %v", err)
	}
	setLinkTenantStatus(t, app, tenantID, "suspended")

	before := exchangeEntryCount()
	location := oauthCallbackFreshState(t, mux)
	if !strings.Contains(location, "/en/login?oauth=account_not_active") {
		t.Fatalf("Location = %q, want account_not_active (bound beats unverified)", location)
	}
	if n := exchangeEntryCount(); n != before {
		t.Errorf("exchange entries %d -> %d, want unchanged", before, n)
	}
	rows = identityRows(t, app, providerGoogle, "1234567890")
	if got := rows[0].GetDateTime("last_login").Time().Format("2006-01-02T15:04:05Z"); got != sentinel {
		t.Errorf("last_login = %q, want sentinel %q untouched", got, sentinel)
	}
}

func TestOAuthCallback_SuspensionDuringResolveMintsNoCode(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "owner@example.com")
	app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		if e.Record.Id == tenantID {
			e.Record.Set("status", "suspended")
		}
		return e.Next()
	})

	before := exchangeEntryCount()
	location := oauthCallbackFreshState(t, mux)
	if !strings.Contains(location, "/en/login?oauth=account_not_active") {
		t.Fatalf("Location = %q, want account_not_active", location)
	}
	if n := exchangeEntryCount(); n != before {
		t.Errorf("exchange entries %d -> %d, want unchanged", before, n)
	}
}

func TestOAuthCallback_IdentityStoreFailureIsGenericFailure(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	t.Setenv("OZ_GOOGLE_CLIENT_SECRET", "secret")
	restore := fakeGoogleToken(t, validClaims("client-abc"))
	defer restore()
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	if _, err := app.DB().NewQuery("DROP TABLE " + identityCollection).Execute(); err != nil {
		t.Fatalf("drop %s: %v", identityCollection, err)
	}
	before := exchangeEntryCount()
	location := oauthCallbackFreshState(t, mux)
	if !strings.Contains(location, "/en/login?oauth=failed") {
		t.Fatalf("Location = %q, want generic failed", location)
	}
	if n := exchangeEntryCount(); n != before {
		t.Errorf("exchange entries %d -> %d, want unchanged", before, n)
	}
	if tenant := tenantByEmail(t, app, "owner@example.com"); tenant != nil {
		t.Error("store failure must not create a tenant")
	}
}
