package main

import (
	"bytes"
	"errors"
	"go/ast"
	"go/parser"
	"go/token"
	"log"
	"net/http"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

func captureResidualLog(t *testing.T, fn func()) string {
	t.Helper()
	var buf bytes.Buffer
	origOut := log.Writer()
	log.SetOutput(&buf)
	defer log.SetOutput(origOut)
	fn()
	return buf.String()
}

func assertResidualMasked(t *testing.T, out, email string) {
	t.Helper()
	local := strings.Split(email, "@")[0]
	if strings.Contains(out, email) || strings.Contains(out, local) {
		t.Errorf("output leaked raw email: %q", out)
	}
	if want := maskEmail(email); !strings.Contains(out, want) {
		t.Errorf("output = %q, want masked email %q present", out, want)
	}
}

func setResidualTenantEmail(t *testing.T, app *tests.TestApp, tenantID, email string) {
	t.Helper()
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		t.Fatalf("find tenant: %v", err)
	}
	tenant.Set("email", email)
	if err := app.Save(tenant); err != nil {
		t.Fatalf("set tenant email: %v", err)
	}
}

// TestResidual_LogsMaskEmail: the last non-ruling raw-email sites from
// LICENSE-EMAIL-LOG-MASK-RESIDUAL. The SMTP Rcpt error feeder is the
// highest-value one: it re-injected the raw recipient into every
// caller log line that had already been masked, via %v on the error.
// The rest are identity audit/error returns, the web pause/resume
// audit actor, and the desktop-link delivery failure. Behavioural
// arms drive all nine sites; an AST guard over the owned files stops
// regrowth. Sender-identity and build-integrity sites are excluded:
// they still need an operator-identification ruling.
func TestResidual_LogsMaskEmail(t *testing.T) {
	residualSMTPAndIdentityAuditMaskArms(t)
	residualIdentityFailureMaskArms(t)
	residualWebAndDesktopMaskArms(t)
	residualNoRawEmailArgs(t)
}

func residualSMTPAndIdentityAuditMaskArms(t *testing.T) {
	t.Run("smtp rcpt rejection error", func(t *testing.T) {
		host, port := runScriptedSMTP(t, smtpScript{
			replies: map[string]string{"RCPT": "550 5.1.1 no such user"},
			cert:    testTLSCertPtr(t),
		})
		email := "secretrcptreject@example.com"
		err := sendMailSMTP(host, port, "", "", "sender@example.com",
			[]string{email}, []byte("Subject: t\r\n\r\nbody\r\n"))
		if err == nil {
			t.Fatal("rcpt rejection must error")
		}
		if !strings.Contains(err.Error(), "smtp.Rcpt") {
			t.Errorf("err = %q, want smtp.Rcpt framing kept", err)
		}
		assertResidualMasked(t, err.Error(), email)
	})

	t.Run("identity audit collection missing", func(t *testing.T) {
		app := newIdentityApp(t)
		email := "secretidentmissing@example.com"
		out := captureResidualLog(t, func() {
			recordIdentityEvent(app, providerGoogle, "sub-mask-missing", email, IdentityCreated, "")
		})
		assertResidualMasked(t, out, email)
	})

	t.Run("identity audit save failure", func(t *testing.T) {
		app := newIdentityApp(t)
		if err := ensureIdentityEventsCollection(app); err != nil {
			t.Fatalf("ensureIdentityEventsCollection: %v", err)
		}
		email := "secretidentsavefail@example.com"
		out := captureResidualLog(t, func() {
			recordIdentityEvent(app, providerGoogle, strings.Repeat("s", 256), email, IdentityCreated, "")
		})
		assertResidualMasked(t, out, email)
	})
}

func residualIdentityFailureMaskArms(t *testing.T) {
	t.Run("identity mark verified failure", func(t *testing.T) {
		app := newIdentityApp(t)
		email := "secretidentmarkfail@example.com"
		if _, err := createTenantForEmail(app, email); err != nil {
			t.Fatalf("createTenantForEmail: %v", err)
		}
		app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced tenant update failure")
		})
		_, _, err := resolveIdentity(app, providerGoogle, "sub-mask-mark", email, true, "")
		if err == nil {
			t.Fatal("mark-verified failure must error")
		}
		assertResidualMasked(t, err.Error(), email)
	})

	t.Run("identity create tenant failure", func(t *testing.T) {
		app := newIdentityApp(t)
		email := "secretidentcreatefail@example.com"
		app.OnRecordCreateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced tenant create failure")
		})
		_, _, err := resolveIdentity(app, providerGoogle, "sub-mask-create", email, true, "")
		if err == nil {
			t.Fatal("create-tenant failure must error")
		}
		assertResidualMasked(t, err.Error(), email)
	})

	t.Run("identity verify created tenant failure", func(t *testing.T) {
		app := newIdentityApp(t)
		email := "secretidentverifyfail@example.com"
		app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced tenant update failure")
		})
		_, _, err := resolveIdentity(app, providerGoogle, "sub-mask-verify", email, true, "")
		if err == nil {
			t.Fatal("verify-created failure must error")
		}
		assertResidualMasked(t, err.Error(), email)
	})
}

func residualWebAndDesktopMaskArms(t *testing.T) {
	t.Run("web pause audit actor", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		email := "secretwebpause@example.com"
		token := seedWebResumeTenant(t, app, "maskpause000001", "active", time.Time{}, time.Time{})
		setResidualTenantEmail(t, app, "maskpause000001", email)
		var code int
		out := captureResidualLog(t, func() {
			rec := doJSON(mux, http.MethodPost, webPausePath, "Bearer "+token, `{"pause_months":1}`)
			code = rec.Code
			if rec.Code != http.StatusOK {
				t.Errorf("pause: expected 200, got %d: %s", rec.Code, rec.Body.String())
			}
		})
		if code != http.StatusOK {
			t.Fatalf("pause status = %d, want 200", code)
		}
		assertResidualMasked(t, out, email)
	})

	t.Run("web resume audit actor", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		now := time.Now().UTC()
		email := "secretwebresume@example.com"
		token := seedWebResumeTenant(t, app, "maskresume00001", "paused",
			now.Add(-10*24*time.Hour), now.Add(80*24*time.Hour))
		setResidualTenantEmail(t, app, "maskresume00001", email)
		var code int
		out := captureResidualLog(t, func() {
			rec := doJSON(mux, http.MethodPost, webResumePath, "Bearer "+token, `{}`)
			code = rec.Code
			if rec.Code != http.StatusOK {
				t.Errorf("resume: expected 200, got %d: %s", rec.Code, rec.Body.String())
			}
		})
		if code != http.StatusOK {
			t.Fatalf("resume status = %d, want 200", code)
		}
		assertResidualMasked(t, out, email)
	})

	t.Run("desktop link delivery failure", func(t *testing.T) {
		app, mux := dashboardMux(t)
		defer app.Cleanup()
		email := "secretdesktoplink@example.com"
		seedDashboardTenant(t, app, email)
		t.Setenv("OZ_SMTP_HOST", "test.local")
		orig := sendOTPEmail
		sendOTPEmail = func(to, code string) error {
			return errors.New("forced delivery failure")
		}
		defer func() { sendOTPEmail = orig }()
		var code int
		out := captureResidualLog(t, func() {
			rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request",
				"Bearer key-"+email, `{"machine_id":"mach-1","email":"`+email+`"}`)
			code = rec.Code
		})
		if code != http.StatusInternalServerError {
			t.Fatalf("delivery failure status = %d, want 500", code)
		}
		assertResidualMasked(t, out, email)
	})
}

func residualNoRawEmailArgs(t *testing.T) {
	t.Run("no raw email log or error args in owned files", func(t *testing.T) {
		rawExprs := []string{"email", "rcpt", `tenant.GetString("email")`}
		for _, path := range []string{
			"smtp_mail.go", "identities.go", "pause.go", "resume.go", "desktop_link_email.go",
		} {
			residualCheckRawEmailFile(t, path, rawExprs)
		}
	})
}

func residualIsLogOrErrorfCall(call *ast.CallExpr) bool {
	sel, ok := call.Fun.(*ast.SelectorExpr)
	if !ok {
		return false
	}
	pkg, ok := sel.X.(*ast.Ident)
	if !ok {
		return false
	}
	isLog := pkg.Name == "log" &&
		(sel.Sel.Name == "Print" || sel.Sel.Name == "Printf" || sel.Sel.Name == "Println")
	isErrorf := pkg.Name == "fmt" && sel.Sel.Name == "Errorf"
	return isLog || isErrorf
}

func residualCheckRawEmailFile(t *testing.T, path string, rawExprs []string) {
	t.Helper()
	fset := token.NewFileSet()
	src, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s: %v", path, err)
	}
	file, err := parser.ParseFile(fset, path, src, parser.ParseComments)
	if err != nil {
		t.Fatalf("parse %s: %v", path, err)
	}
	ast.Inspect(file, func(n ast.Node) bool {
		call, ok := n.(*ast.CallExpr)
		if !ok || len(call.Args) == 0 {
			return true
		}
		if !residualIsLogOrErrorfCall(call) {
			return true
		}
		for _, arg := range call.Args[1:] {
			text := nodeText(src, fset, arg)
			if text == "" || strings.Contains(text, "maskEmail") {
				continue
			}
			for _, raw := range rawExprs {
				if mentionsSecret(text, []string{raw}) {
					pos := fset.Position(call.Pos())
					t.Errorf("%s:%d logs/returns raw email expression %q; wrap in maskEmail",
						path, pos.Line, text)
					break
				}
			}
		}
		return true
	})
}
