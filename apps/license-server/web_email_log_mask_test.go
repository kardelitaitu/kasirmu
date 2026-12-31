package main

import (
	"bytes"
	"errors"
	"log"
	"net/http"
	"strings"
	"testing"
)

// TestWebAuthHandlers_LogsMaskEmail: the web_password / web_otp
// handlers printed the submitter's raw email on register,
// request-password-reset and request-otp log lines (and createTenant's
// success line + save-failure error, which those handlers log).
// Sibling admin/contact/enterprise-trial lines already render
// addresses through maskEmail; log aggregation needs only that form.
// Each arm below drives one reachable log line and asserts the raw
// local part never reaches the log while the masked form does.
func TestWebAuthHandlers_LogsMaskEmail(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "secretperson001", "secretperson001", "active")
	seedTenant(t, app, "secretperson002", "secretperson002", "suspended")

	run := func(t *testing.T, email, path, body string, wantCode int) {
		t.Helper()
		resetRateLimiters()
		var buf bytes.Buffer
		origOut := log.Writer()
		log.SetOutput(&buf)
		rec := webRequest(t, se, http.MethodPost, path, body, "http://localhost:4321", "")
		log.SetOutput(origOut)
		if rec.Code != wantCode {
			t.Fatalf("%s: got %d, want %d: %s", path, rec.Code, wantCode, rec.Body.String())
		}
		out := buf.String()
		local := strings.Split(email, "@")[0]
		if strings.Contains(out, email) || strings.Contains(out, local) {
			t.Errorf("%s log leaked raw email: %q", path, out)
		}
		if want := maskEmail(email); !strings.Contains(out, want) {
			t.Errorf("%s log = %q, want masked email %q present", path, out, want)
		}
	}

	t.Run("register no smtp", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "")
		run(t, "secretreg001@example.com", "/api/v1/web/register",
			`{"email":"secretreg001@example.com","password":"RegisterPw!1"}`, http.StatusServiceUnavailable)
	})
	t.Run("request password reset no smtp", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "")
		run(t, "secretreset001@example.com", "/api/v1/web/request-password-reset",
			`{"email":"secretreset001@example.com"}`, http.StatusServiceUnavailable)
	})
	t.Run("request otp no smtp", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "")
		run(t, "secretotp001@example.com", "/api/v1/web/request-otp",
			`{"email":"secretotp001@example.com"}`, http.StatusServiceUnavailable)
	})
	t.Run("register existing account notified", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		orig := sendExistingAccountEmail
		sendExistingAccountEmail = func(to string) error { return nil }
		defer func() { sendExistingAccountEmail = orig }()
		run(t, "secretperson001@example.com", "/api/v1/web/register",
			`{"email":"secretperson001@example.com","password":"RegisterPw!1"}`, http.StatusOK)
	})
	t.Run("register existing account notice failed", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		orig := sendExistingAccountEmail
		sendExistingAccountEmail = func(to string) error { return errors.New("smtp down (simulated)") }
		defer func() { sendExistingAccountEmail = orig }()
		run(t, "secretperson001@example.com", "/api/v1/web/register",
			`{"email":"secretperson001@example.com","password":"RegisterPw!1"}`, http.StatusInternalServerError)
	})
	t.Run("register fresh success", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		orig := sendOTPEmail
		sendOTPEmail = func(to, code string) error { return nil }
		defer func() { sendOTPEmail = orig }()
		run(t, "secretfresh001@example.com", "/api/v1/web/register",
			`{"email":"secretfresh001@example.com","password":"RegisterPw!1"}`, http.StatusOK)
	})
	t.Run("register reserved admin identity", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		t.Setenv("OZ_ADMIN_EMAIL", "secretadmin001@example.com")
		orig := sendExistingAccountEmail
		sendExistingAccountEmail = func(to string) error { return nil }
		defer func() { sendExistingAccountEmail = orig }()
		run(t, "secretadmin001@example.com", "/api/v1/web/register",
			`{"email":"secretadmin001@example.com","password":"RegisterPw!1"}`, http.StatusOK)
	})
	t.Run("register reserved admin notice failed", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		t.Setenv("OZ_ADMIN_EMAIL", "secretadmin002@example.com")
		orig := sendExistingAccountEmail
		sendExistingAccountEmail = func(to string) error { return errors.New("smtp down (simulated)") }
		defer func() { sendExistingAccountEmail = orig }()
		run(t, "secretadmin002@example.com", "/api/v1/web/register",
			`{"email":"secretadmin002@example.com","password":"RegisterPw!1"}`, http.StatusInternalServerError)
	})
	t.Run("request otp reserved admin identity", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		t.Setenv("OZ_ADMIN_EMAIL", "secretadmin003@example.com")
		run(t, "secretadmin003@example.com", "/api/v1/web/request-otp",
			`{"email":"secretadmin003@example.com"}`, http.StatusOK)
	})
	t.Run("request otp not active", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		run(t, "secretperson002@example.com", "/api/v1/web/request-otp",
			`{"email":"secretperson002@example.com"}`, http.StatusOK)
	})
	t.Run("request otp fresh success", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "test.local")
		orig := sendOTPEmail
		sendOTPEmail = func(to, code string) error { return nil }
		defer func() { sendOTPEmail = orig }()
		run(t, "secretotp002@example.com", "/api/v1/web/request-otp",
			`{"email":"secretotp002@example.com"}`, http.StatusOK)
	})
}
