package main

import (
	"errors"
	"log"
	"net/http"
	"net/http/httptest"
	"regexp"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// ── Seed helpers ────────────────────────────────────────────────

func seedApprovalCode(t *testing.T, app *tests.TestApp, code, email, status string) {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId("enterprise_approvals")
	if err != nil {
		t.Fatalf("enterprise_approvals collection not found: %v", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("code", code)
	rec.Set("email", email)
	rec.Set("status", status)
	if err := app.Save(rec); err != nil {
		t.Fatalf("failed to seed approval code %q: %v", code, err)
	}
}

func seedAdminTenant(t *testing.T, app *tests.TestApp, email, apiKey string) {
	t.Helper()
	// LSE-9: admin endpoints no longer accept any valid tenant api_key —
	// they require OZ_ADMIN_KEY (or an admin-tenant web session). Tests
	// that seed an "admin tenant" authorize via the bearer key, so seeding
	// also arms the env with the SAME key the test will present.
	t.Setenv("OZ_ADMIN_KEY", apiKey)
	tenantColl, _ := app.FindCollectionByNameOrId("tenants")
	tenant := core.NewRecord(tenantColl)
	tenant.Set("email", email)
	tenant.Set("phone", "-")
	tenant.Set("status", "active")
	hash, lookup, err := hashAPIKey(apiKey)
	if err != nil {
		t.Fatalf("failed to hash api_key: %v", err)
	}
	tenant.Set("api_key", hash)
	tenant.Set("api_key_lookup", lookup)
	if err := app.Save(tenant); err != nil {
		t.Fatalf("failed to seed admin tenant %q: %v", email, err)
	}
}

// ── Enterprise Trial Handler Tests ──────────────────────────────

func TestEnterpriseTrial_MissingApprovalCode(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"email": "test@example.com"}`),
		ExpectedStatus:  400,
		ExpectedContent: []string{`"error"`, "approval_code is required"},
	})
}

func TestEnterpriseTrial_MissingEmail(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"approval_code": "ENT-TESTCODE123"}`),
		ExpectedStatus:  400,
		ExpectedContent: []string{`"error"`, "email is required"},
	})
}

func TestEnterpriseTrial_InvalidApprovalCode(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"approval_code": "ENT-INVALIDCODE", "email": "test@example.com"}`),
		ExpectedStatus:  403,
		ExpectedContent: []string{`"error"`, "invalid approval code"},
	})
}

func TestEnterpriseTrial_CodeAlreadyRedeemed(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"approval_code": "ENT-REDEEMED-01", "email": "test@example.com"}`),
		ExpectedStatus:  409,
		ExpectedContent: []string{`"error"`, "already been redeemed"},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedApprovalCode(t.(*testing.T), app, "ENT-REDEEMED-01", "used@example.com", "redeemed")
		},
	})
}

func TestEnterpriseTrial_Success_NewTenant(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"approval_code": "ENT-VALIDCODE-01", "email": "enterprise@test.com"}`),
		ExpectedStatus:  200,
		ExpectedContent: []string{`"status"`, "trial_key_minted", `"tier_key"`, "enterprise"},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedApprovalCode(t.(*testing.T), app, "ENT-VALIDCODE-01", "enterprise@test.com", "unused")
		},
	})
}

func TestEnterpriseTrial_Success_ExistingTenant(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"approval_code": "ENT-EXISTING-01", "email": "existing@test.com"}`),
		ExpectedStatus:  200,
		ExpectedContent: []string{`"status"`, "trial_key_minted"},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedApprovalCode(t.(*testing.T), app, "ENT-EXISTING-01", "existing@test.com", "unused")
			seedTenant(t.(*testing.T), app, "existten0000001", "dummyapikey00001", "active")
		},
	})
}

// ── Admin Code Generation Tests ────────────────────────────────

func TestGenerateCode_Unauthorized(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/admin/enterprise-codes",
		ExpectedStatus:  401,
		ExpectedContent: []string{`"error"`, "header required"},
	})
}

func TestGenerateCode_Success(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/admin/enterprise-codes",
		Body:            strings.NewReader(`{"email": "prospect@corp.com", "prospect_name": "Acme Corp"}`),
		Headers:         map[string]string{"Authorization": "Bearer adminapikey00001"},
		ExpectedStatus:  200,
		ExpectedContent: []string{`"status"`, "unused", `"email"`, "prospect@corp.com"},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedAdminTenant(t.(*testing.T), app, "admin@test.com", "adminapikey00001")
		},
	})
}

func TestGenerateCode_CustomCode(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/admin/enterprise-codes",
		Body:            strings.NewReader(`{"custom_code": "ENT-MYCUSTOM-CODE1"}`),
		Headers:         map[string]string{"Authorization": "Bearer adminapikey00002"},
		ExpectedStatus:  200,
		ExpectedContent: []string{`"code"`, "ENT-MYCUSTOM-CODE1"},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedAdminTenant(t.(*testing.T), app, "admin2@test.com", "adminapikey00002")
		},
	})
}

func TestGenerateCode_DuplicateCode(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/admin/enterprise-codes",
		Body:            strings.NewReader(`{"custom_code": "ENT-DUPLICATE-01"}`),
		Headers:         map[string]string{"Authorization": "Bearer adminapikey00003"},
		ExpectedStatus:  409,
		ExpectedContent: []string{`"error"`, "code already exists"},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedApprovalCode(t.(*testing.T), app, "ENT-DUPLICATE-01", "first@test.com", "unused")
			seedAdminTenant(t.(*testing.T), app, "admin3@test.com", "adminapikey00003")
		},
	})
}

// ── Trial Segmentation Tests ───────────────────────────────────

func TestTrialSegmentation_EnterpriseSelfServe(t *testing.T) {
	tier, days := trialSegmentation("enterprise_self_serve")
	if tier != "enterprise" {
		t.Errorf("expected tier 'enterprise', got %q", tier)
	}
	if days != 30 {
		t.Errorf("expected 30 days, got %d", days)
	}
}

func TestTrialSegmentation_BackwardCompatibility(t *testing.T) {
	tests := []struct {
		vertical string
		tier     string
		days     int
	}{
		{"", "plus", 14},
		{"restaurant", "pro", 14},
		{"cafe", "pro", 14},
		{"enterprise_referral", "pro", 30},
		{"enterprise_self_serve", "enterprise", 30},
		{"unknown", "plus", 14},
	}
	for _, tt := range tests {
		tier, days := trialSegmentation(tt.vertical)
		if tier != tt.tier || days != tt.days {
			t.Errorf("trialSegmentation(%q) = (%q, %d), want (%q, %d)",
				tt.vertical, tier, days, tt.tier, tt.days)
		}
	}
}

func TestGenerateEnterpriseTrialKey_Prefix(t *testing.T) {
	key := generateEnterpriseTrialKey()
	if !strings.HasPrefix(key, "OZ-ENTR-") {
		t.Errorf("expected key prefix 'OZ-ENTR-', got %q", key)
	}
	if len(key) < 16 {
		t.Errorf("key too short: %q (len=%d)", key, len(key))
	}
}

// TestGenerateEnterpriseTrialKey_Uniqueness pins the LSE-17 fix: keys
// must come from crypto/rand, not time.Now().UnixNano() jitter. The old
// implementation walked the clock in 16 time.Sleep(1) steps per key, so
// rapidly generated keys were trivially predictable (and mutually
// correlated). 200 rapid keys must all be distinct and in-format.
func TestGenerateEnterpriseTrialKey_Uniqueness(t *testing.T) {
	seen := make(map[string]bool, 200)
	re := regexp.MustCompile(`^OZ-ENTR-[A-HJ-NP-Z2-9]{5}-[A-HJ-NP-Z2-9]{11}$`)
	for i := 0; i < 200; i++ {
		key := generateEnterpriseTrialKey()
		if !re.MatchString(key) {
			t.Fatalf("key %d out of format: %q", i, key)
		}
		if seen[key] {
			t.Fatalf("duplicate key after %d draws: %q (entropy source broken?)", i+1, key)
		}
		seen[key] = true
	}
}

func TestGenerateApprovalCode_Prefix(t *testing.T) {
	code := generateApprovalCode()
	if !strings.HasPrefix(code, "ENT-") {
		t.Errorf("expected code prefix 'ENT-', got %q", code)
	}
	// ENT- + 4 bytes hex-encoded = ENT-XXXXXXXX (12 chars)
	if len(code) != 12 {
		t.Errorf("expected code length 12, got %d: %q", len(code), code)
	}
}

// ── Edge case tests for enterprise_trial.go ──────────────────

func TestEnterpriseTrial_InvalidJSONBody(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`not json`),
		ExpectedStatus:  400,
		ExpectedContent: []string{"invalid JSON body"},
	})
}

func TestEnterpriseTrial_TooShortApprovalCode(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"approval_code": "SHORT", "email": "test@example.com"}`),
		ExpectedStatus:  400,
		ExpectedContent: []string{"invalid approval_code format"},
	})
}

func TestEnterpriseTrial_EmailNormalization(t *testing.T) {
	// Email should be lowercased and trimmed
	runScenario(t, &tests.ApiScenario{
		Method:          "POST",
		URL:             "/api/v1/license/enterprise-trial",
		Body:            strings.NewReader(`{"approval_code": "ENT-VALIDCODE-02", "email": "  Enterprise@Test.COM  "}`),
		ExpectedStatus:  200,
		ExpectedContent: []string{"trial_key_minted", "enterprise@test.com"},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedApprovalCode(t.(*testing.T), app, "ENT-VALIDCODE-02", "enterprise@test.com", "unused")
		},
	})
}

func TestEnterpriseTrial_ResponseFieldsComplete(t *testing.T) {
	runScenario(t, &tests.ApiScenario{
		Method:         "POST",
		URL:            "/api/v1/license/enterprise-trial",
		Body:           strings.NewReader(`{"approval_code": "ENT-VALIDCODE-03", "email": "resp@test.com"}`),
		ExpectedStatus: 200,
		ExpectedContent: []string{
			`"status"`, "trial_key_minted",
			`"license_key"`,
			`"email"`, "resp@test.com",
			`"tier_key"`, "enterprise",
			`"days"`,
			`"expires_at"`,
		},
		BeforeTestFunc: func(t testing.TB, app *tests.TestApp, e *core.ServeEvent) {
			seedApprovalCode(t.(*testing.T), app, "ENT-VALIDCODE-03", "resp@test.com", "unused")
		},
	})
}

// TestEnterpriseTrial_FailedRedeemSaveRollsBackTheMintedKey pins LIC-03: the
// handler mints the key before marking the approval code redeemed, and a
// failed redeem save used to be ignored as non-fatal, leaving the code
// "unused" while the minted key stayed live. Every replay of the request then
// minted another 30-day Enterprise key. The failed save must fail closed: the
// minted key is removed and the request answers 500, so a retry mints once.
func TestEnterpriseTrial_FailedRedeemSaveRollsBackTheMintedKey(t *testing.T) {
	app, se := setupDirectApp(t)
	seedApprovalCode(t, app, "ENT-FAILREDEEM-01", "retry-enterprise@test.com", "unused")

	var failRedeem atomic.Bool
	failRedeem.Store(true)
	app.OnRecordUpdateExecute("enterprise_approvals").BindFunc(func(e *core.RecordEvent) error {
		if failRedeem.Load() {
			return errors.New("forced approval-code save failure")
		}
		return e.Next()
	})

	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("failed to build mux: %v", err)
	}

	redeem := func() *httptest.ResponseRecorder {
		body := `{"approval_code":"ENT-FAILREDEEM-01","email":"retry-enterprise@test.com"}`
		req := httptest.NewRequest(http.MethodPost, "/api/v1/license/enterprise-trial", strings.NewReader(body))
		req.Header.Set("Content-Type", "application/json")
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, req)
		return rec
	}

	first := redeem()
	if first.Code != http.StatusInternalServerError {
		t.Fatalf("a failed redemption write must answer 500, got %d: %s", first.Code, first.Body.String())
	}
	if keys := countRecords(t, app, "license_keys"); keys != 0 {
		t.Fatalf("the minted key must be rolled back when the code cannot be marked redeemed, %d key(s) remain", keys)
	}
	codeRec, err := app.FindFirstRecordByData("enterprise_approvals", "code", "ENT-FAILREDEEM-01")
	if err != nil {
		t.Fatalf("approval code missing after the failed redemption: %v", err)
	}
	if status := codeRec.GetString("status"); status != "unused" {
		t.Fatalf("a failed redemption must leave the code unused, got %q", status)
	}

	failRedeem.Store(false)
	second := redeem()
	if second.Code != http.StatusOK {
		t.Fatalf("the retry must mint the trial, got %d: %s", second.Code, second.Body.String())
	}
	if keys := countRecords(t, app, "license_keys"); keys != 1 {
		t.Fatalf("one approval code must mint exactly one key, got %d", keys)
	}
}

func TestGenerateEnterpriseTrialKey_Unique(t *testing.T) {
	seen := make(map[string]bool)
	for i := 0; i < 50; i++ {
		key := generateEnterpriseTrialKey()
		if seen[key] {
			t.Fatalf("duplicate key generated: %q on iteration %d", key, i)
		}
		seen[key] = true
	}
}

func TestGenerateEnterpriseTrialKey_Charset(t *testing.T) {
	// Random part of key should only contain characters from the charset (no I/O/0/1)
	// The prefix OZ-ENTR- contains O which is fine
	const forbidden = "IO01"
	for i := 0; i < 20; i++ {
		key := generateEnterpriseTrialKey()
		randPart := key[8:] // skip OZ-ENTR-
		for _, ch := range randPart {
			if ch == '-' {
				continue // separator
			}
			if strings.ContainsRune(forbidden, ch) {
				t.Errorf("key %q random part contains forbidden char %c", key, ch)
			}
		}
	}
}

// ── Slice B (2026-12-29): rollback-delete residual, request refusals,
// and the entropy seam ────────────────────────────────────────────────

// TestEnterpriseTrial_RollbackDeleteFailureStillRefuses pins the LIC-03
// residual arm: when BOTH the redeem save and the rollback delete of
// the minted key fail, the handler must still answer 500 without
// handing out the key and must leave the approval code unused. The
// orphaned key row is the known residual (logged for the operator);
// silently succeeding or consuming the code would be worse.
func TestEnterpriseTrial_RollbackDeleteFailureStillRefuses(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedApprovalCode(t, app, "ENT-ROLLBACK-DEL1", "rollback-del@test.com", "unused")
	app.OnRecordUpdateExecute("enterprise_approvals").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced approval-code save failure")
	})
	app.OnRecordDeleteExecute("license_keys").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced rollback delete failure")
	})

	rec := servePost(t, se, "/api/v1/license/enterprise-trial", "", nil,
		`{"approval_code":"ENT-ROLLBACK-DEL1","email":"rollback-del@test.com"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("double-failure redemption: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "license_key") {
		t.Errorf("refused redemption leaked a license key: %s", rec.Body.String())
	}
	codeRec, err := app.FindFirstRecordByData("enterprise_approvals", "code", "ENT-ROLLBACK-DEL1")
	if err != nil {
		t.Fatal(err)
	}
	if status := codeRec.GetString("status"); status != "unused" {
		t.Errorf("code status = %q, want unused after a refused redemption", status)
	}
	if keys := countRecords(t, app, "license_keys"); keys != 1 {
		t.Errorf("license_keys = %d, want the 1 orphaned key the failed rollback could not remove", keys)
	}
}

// TestEnterpriseTrial_RequestRefusalsDoNotConsumeCode pins the
// pre-rate-limit validation arms: whitespace-only fields are "required"
// refusals after trimming, a display-name email is not a bare address,
// and an oversized body is refused by the 16KB cap — none of them may
// consume the approval code or mint a key.
func TestEnterpriseTrial_RequestRefusalsDoNotConsumeCode(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedApprovalCode(t, app, "ENT-REFUSALS-001", "refusals@test.com", "unused")

	cases := []struct {
		name string
		body string
		want string
	}{
		{"whitespace code", `{"approval_code":"   ","email":"refusals@test.com"}`, "approval_code is required"},
		{"whitespace email", `{"approval_code":"ENT-REFUSALS-001","email":"   "}`, "email is required"},
		{"display-name email", `{"approval_code":"ENT-REFUSALS-001","email":"Refusals <refusals@test.com>"}`, "invalid email address"},
		{"oversized body", `{"approval_code":"ENT-REFUSALS-001","email":"refusals@test.com","pad":"` + strings.Repeat("x", 17*1024) + `"}`, "invalid JSON body"},
	}
	for _, tc := range cases {
		rec := servePost(t, se, "/api/v1/license/enterprise-trial", "", nil, tc.body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s: got %d, want 400: %s", tc.name, rec.Code, rec.Body.String())
		}
		if !strings.Contains(rec.Body.String(), tc.want) {
			t.Errorf("%s: body %s, want %q", tc.name, rec.Body.String(), tc.want)
		}
	}
	codeRec, err := app.FindFirstRecordByData("enterprise_approvals", "code", "ENT-REFUSALS-001")
	if err != nil {
		t.Fatal(err)
	}
	if status := codeRec.GetString("status"); status != "unused" {
		t.Errorf("code consumed by refused requests: %q", status)
	}
	if keys := countRecords(t, app, "license_keys"); keys != 0 {
		t.Errorf("license_keys = %d, want 0 after refusals", keys)
	}
	if tenants := countRecords(t, app, "tenants"); tenants != 0 {
		t.Errorf("tenants = %d, want 0 after refusals", tenants)
	}
}

// TestGenerateEnterpriseTrialKey_UsesEntropySeam pins that enterprise
// trial keys draw from the shared randRead CSPRNG seam (the same seam
// every sibling minter uses), so the byte-to-charset mapping is
// deterministic under a stubbed source: byte i maps to
// charset[i%32], giving the exact key below. Drawing crypto/rand
// directly would bypass the seam (and any future entropy policy).
func TestGenerateEnterpriseTrialKey_UsesEntropySeam(t *testing.T) {
	orig := randRead
	defer func() { randRead = orig }()
	randRead = func(b []byte) (int, error) {
		for i := range b {
			b[i] = byte(i)
		}
		return len(b), nil
	}
	// charset = ABCDEFGHJKLMNPQRSTUVWXYZ23456789; bytes 0..15 map to
	// ABCDEFGHJKLMNPQR, split 5/11 after the OZ-ENTR- prefix.
	if got, want := generateEnterpriseTrialKey(), "OZ-ENTR-ABCDE-FGHJKLMNPQR"; got != want {
		t.Errorf("key under stubbed entropy = %q, want %q", got, want)
	}
}

// TestEnterpriseTrial_ApprovalCodeMaskedInNotesAndLog pins twin parity
// with handleGenerateEnterpriseCode, which logs approval codes through
// maskLicenseKey (fully "***" at generated/custom-minimum length). The
// redeem handler instead wrote ApprovalCode[:4]+"****" into the minted
// key's notes and the success log line: harmless for generated codes
// (the constant "ENT-"), but custom codes may be as short as 8
// characters, so the prefix disclosed half the bearer secret into a
// stored field and the log stream.
func TestEnterpriseTrial_ApprovalCodeMaskedInNotesAndLog(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedApprovalCode(t, app, "QZXW99AB", "masked-code@test.com", "unused")

	var logBuf strings.Builder
	origOut := log.Writer()
	log.SetOutput(&logBuf)
	defer log.SetOutput(origOut)

	rec := servePost(t, se, "/api/v1/license/enterprise-trial", "", nil,
		`{"approval_code":"QZXW99AB","email":"masked-code@test.com"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("redemption: got %d, want 200: %s", rec.Code, rec.Body.String())
	}
	keys, err := app.FindRecordsByFilter("license_keys", "", "", 0, 0, nil)
	if err != nil {
		t.Fatal(err)
	}
	if len(keys) != 1 {
		t.Fatalf("license_keys = %d, want 1", len(keys))
	}
	notes := keys[0].GetString("notes")
	if strings.Contains(notes, "QZXW") || strings.Contains(notes, "99AB") {
		t.Errorf("minted key notes disclose approval-code material: %q", notes)
	}
	if !strings.Contains(notes, "approval code ***;") {
		t.Errorf("minted key notes = %q, want fully masked approval code", notes)
	}
	if strings.Contains(logBuf.String(), "QZXW") || strings.Contains(logBuf.String(), "99AB") {
		t.Errorf("success log discloses approval-code material: %q", logBuf.String())
	}
	// Same line, same rule for the email: sibling admin/dashboard log
	// lines render addresses through maskEmail, so the raw tenant
	// address must not ride into log aggregation here either.
	if strings.Contains(logBuf.String(), "masked-code@test.com") || strings.Contains(logBuf.String(), "masked-code") {
		t.Errorf("success log discloses raw email: %q", logBuf.String())
	}
	if want := maskEmail("masked-code@test.com"); !strings.Contains(logBuf.String(), want) {
		t.Errorf("success log = %q, want masked email %q present", logBuf.String(), want)
	}
}
