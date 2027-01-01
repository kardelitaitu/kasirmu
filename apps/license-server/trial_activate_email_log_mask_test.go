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
)

func captureTrialActivateLog(t *testing.T, fn func()) string {
	t.Helper()
	var buf bytes.Buffer
	origOut := log.Writer()
	log.SetOutput(&buf)
	defer log.SetOutput(origOut)
	fn()
	return buf.String()
}

func assertTrialActivateMasked(t *testing.T, out, email string) {
	t.Helper()
	local := strings.Split(email, "@")[0]
	if strings.Contains(out, email) || strings.Contains(out, local) {
		t.Errorf("log leaked raw email: %q", out)
	}
	if want := maskEmail(email); !strings.Contains(out, want) {
		t.Errorf("log = %q, want masked email %q present", out, want)
	}
}

// TestTrialActivate_LogsMaskEmail: the trial/activate cluster printed
// raw tenant emails (trial claim repeat/save failures, trial-email and
// win-back scanner send/sent lines, re-activation, and the concurrent
// tenant-create race lines in activate.go), unlike sibling handlers
// that render addresses through maskEmail. Log aggregation needs only
// the masked form. Behavioural arms drive every reachable site; the
// two activate race lines need a concurrent insert between lookup and
// save, so an AST guard over the three owned files pins those (and
// stops regrowth in this cluster). The invalid-recipient error from
// sendTrialEmail feeds the scanner failure logs, so it is masked too.
func TestTrialActivate_LogsMaskEmail(t *testing.T) {
	trialActivateClaimMaskArms(t)
	trialActivateScannerMaskArms(t)
	trialActivateRecipientMaskArms(t)
	trialActivateNoRawEmailLogArgs(t)
}

func trialActivateClaimMaskArms(t *testing.T) {
	t.Run("trial claim repeat", func(t *testing.T) {
		resetRateLimiters()
		app, _ := setupDirectApp(t)
		defer app.Cleanup()
		email := "secrettrialrepeat@example.com"
		if n, _ := recordTrialClaim(app, email, trialFP1, "", "OZ-1"); n != 1 {
			t.Fatalf("first claim = %d, want 1", n)
		}
		out := captureTrialActivateLog(t, func() {
			if n, _ := recordTrialClaim(app, email, trialFP1, "", "OZ-2"); n != 2 {
				t.Errorf("repeat claim = %d, want 2", n)
			}
		})
		assertTrialActivateMasked(t, out, email)
	})

	t.Run("trial claim first save failure", func(t *testing.T) {
		resetRateLimiters()
		app, _ := setupDirectApp(t)
		defer app.Cleanup()
		app.OnRecordCreateExecute("trial_claims").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced claim failure")
		})
		email := "secrettrialfirst@example.com"
		out := captureTrialActivateLog(t, func() {
			if n, _ := recordTrialClaim(app, email, trialFP1, "", "OZ-1"); n != 1 {
				t.Errorf("claim create failure = %d, want 1", n)
			}
		})
		assertTrialActivateMasked(t, out, email)
	})

	t.Run("trial claim repeat update failure", func(t *testing.T) {
		resetRateLimiters()
		app, _ := setupDirectApp(t)
		defer app.Cleanup()
		email := "secrettrialupdate@example.com"
		if n, _ := recordTrialClaim(app, email, trialFP1, "", "OZ-1"); n != 1 {
			t.Fatalf("first claim = %d, want 1", n)
		}
		app.OnRecordUpdateExecute("trial_claims").BindFunc(func(e *core.RecordEvent) error {
			return errors.New("forced claim update failure")
		})
		out := captureTrialActivateLog(t, func() {
			if n, _ := recordTrialClaim(app, email, trialFP1, "", "OZ-2"); n != 2 {
				t.Errorf("repeat claim = %d, want 2", n)
			}
		})
		assertTrialActivateMasked(t, out, email)
	})
}

func trialActivateScannerMaskArms(t *testing.T) {
	t.Run("trial scanner send failure", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
		t.Setenv("OZ_SMTP_PORT", "1")
		t.Setenv("OZ_SMTP_USER", "")
		t.Setenv("OZ_SMTP_PASSWORD", "")
		app := newTrialEmailTestApp(t)
		defer app.Cleanup()
		email := "secrettrialsendfail@example.com"
		tenant := seedTrialTenant(t, app, email, "+14155551234")
		now := time.Now().UTC()
		seedTrialSubscription(t, app, tenant.Id, "plus", now.Add(-9*24*time.Hour), now.Add(5*24*time.Hour))
		out := captureTrialActivateLog(t, func() { runTrialEmailScanner(app) })
		assertTrialActivateMasked(t, out, email)
	})

	t.Run("trial scanner sent", func(t *testing.T) {
		_, _, captures := sliceHSMTP(t)
		app := newTrialEmailTestApp(t)
		defer app.Cleanup()
		email := "secrettrialsent@example.com"
		tenant := seedTrialTenant(t, app, email, "+14155551234")
		now := time.Now().UTC()
		seedTrialSubscription(t, app, tenant.Id, "plus", now.Add(-9*24*time.Hour), now.Add(5*24*time.Hour))
		out := captureTrialActivateLog(t, func() { runTrialEmailScanner(app) })
		_ = sliceHDrain(t, captures, 1)
		assertTrialActivateMasked(t, out, email)
	})

	t.Run("winback send failure", func(t *testing.T) {
		t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
		t.Setenv("OZ_SMTP_PORT", "1")
		t.Setenv("OZ_SMTP_USER", "")
		t.Setenv("OZ_SMTP_PASSWORD", "")
		app := newTrialEmailTestApp(t)
		defer app.Cleanup()
		email := "secretwinbackfail@example.com"
		tenant := seedTrialTenant(t, app, email, "+14155551234")
		sliceHSeedExpiredSub(t, app, tenant.Id, "expired", time.Now().UTC().Add(-8*24*time.Hour))
		out := captureTrialActivateLog(t, func() { runWinBackScanner(app) })
		assertTrialActivateMasked(t, out, email)
	})

	t.Run("winback sent", func(t *testing.T) {
		_, _, captures := sliceHSMTP(t)
		app := newTrialEmailTestApp(t)
		defer app.Cleanup()
		email := "secretwinbacksent@example.com"
		tenant := seedTrialTenant(t, app, email, "+14155551234")
		sliceHSeedExpiredSub(t, app, tenant.Id, "expired", time.Now().UTC().Add(-8*24*time.Hour))
		out := captureTrialActivateLog(t, func() { runWinBackScanner(app) })
		_ = sliceHDrain(t, captures, 1)
		assertTrialActivateMasked(t, out, email)
	})
}

func trialActivateRecipientMaskArms(t *testing.T) {
	t.Run("invalid recipient error", func(t *testing.T) {
		err := sendTrialEmail("secrettrialbad\n@example.com", "S", "B")
		if err == nil {
			t.Fatal("sendTrialEmail with control char unexpectedly succeeded")
		}
		if strings.Contains(err.Error(), "secrettrialbad") {
			t.Errorf("error leaked raw recipient: %q", err.Error())
		}
		if !strings.Contains(err.Error(), "***") {
			t.Errorf("error = %q, want masked recipient", err.Error())
		}
	})

	t.Run("re-activation", func(t *testing.T) {
		resetRateLimiters()
		app, se := setupDirectApp(t)
		defer app.Cleanup()
		seedTenant(t, app, "secretactiv0001", "secretactivkey1", "active")
		// Distinct email local part: the log legitimately carries the
		// tenant id, which seedTenant would otherwise reuse as the
		// email local part and trip the raw-email assertion.
		tenantRec, err := app.FindRecordById("tenants", "secretactiv0001")
		if err != nil {
			t.Fatal(err)
		}
		tenantRec.Set("email", "secretreactivate001@example.com")
		if err := app.Save(tenantRec); err != nil {
			t.Fatal(err)
		}
		seedSubscription(t, app, "secretactiv0001", "pro", "active")
		seedActivatedLicenseKey(t, app, "OZ-SECRET-ACT01", "pro", "activated",
			"2099-12-31 23:59:59.000Z", "secretactiv0001")
		var recCode int
		out := captureTrialActivateLog(t, func() {
			rec := servePost(t, se, "/api/v1/license/activate", "Bearer secretactivkey1", nil,
				`{"key":"OZ-SECRET-ACT01","email":"secretreactivate001@example.com","machine_id":"fffffffffffffff"}`)
			recCode = rec.Code
			if rec.Code != http.StatusOK {
				t.Errorf("re-activation: expected 200, got %d: %s", rec.Code, rec.Body.String())
			}
		})
		if recCode != http.StatusOK {
			t.Fatalf("re-activation status = %d, want 200", recCode)
		}
		assertTrialActivateMasked(t, out, "secretreactivate001@example.com")
	})
}

// Structural guard for the activate race lines (concurrent-create
// adopt + race-winner reload), which no deterministic test can
// reach without a second writer racing the handler, and against
// regrowth anywhere in the owned cluster.
func trialActivateNoRawEmailLogArgs(t *testing.T) {
	t.Run("no raw email log args in owned files", func(t *testing.T) {
		rawExprs := []string{"email", "toEmail", "req.Email", `GetString("email")`}
		for _, path := range []string{"trial.go", "trial_emails.go", "activate.go"} {
			trialActivateCheckRawEmailFile(t, path, rawExprs)
		}
	})
}

func trialActivateCheckRawEmailFile(t *testing.T, path string, rawExprs []string) {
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
		if !ok || !isLogCall(call) || len(call.Args) == 0 {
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
					t.Errorf("%s:%d logs raw email expression %q; wrap in maskEmail", path, pos.Line, text)
				}
			}
		}
		return true
	})
}
