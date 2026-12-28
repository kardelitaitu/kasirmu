package main

// Coverage slice K (web_otp.go): the OZ_PRODUCTION strict-boolean boot
// gate plus the refusal/error branches the happy paths never reach.

import (
	"errors"
	"net"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// A typo'd OZ_PRODUCTION ("prod", "ture") used to read as false, silently
// skipping every production boot gate keyed on it (admin key, session
// TTL). Strict boolean: the accepted spellings are the union the Rust
// twin accepts for true (1/true/yes/on) plus explicit false spellings;
// anything else must refuse boot, and productionMode itself must fail
// closed (true) so a caller that forgets the boot gate still enforces.
func TestProductionMode_StrictBooleanRefusesTypos(t *testing.T) {
	for _, v := range []string{"1", "true", "TRUE", " yes ", "on", "ON"} {
		t.Setenv("OZ_PRODUCTION", v)
		t.Setenv("OZ_WEB_SESSION_TTL", "")
		if !productionMode() {
			t.Errorf("OZ_PRODUCTION=%q: productionMode() = false, want true", v)
		}
		if err := verifyWebSessionConfig(); err != nil {
			t.Errorf("OZ_PRODUCTION=%q: boot gate must accept a valid spelling: %v", v, err)
		}
	}
	for _, v := range []string{"", "0", "false", "FALSE", " no ", "off"} {
		t.Setenv("OZ_PRODUCTION", v)
		// Even an invalid TTL is forgiven outside production (runtime
		// fallback), so the gate must pass for explicit false spellings.
		t.Setenv("OZ_WEB_SESSION_TTL", "not-a-duration")
		if productionMode() {
			t.Errorf("OZ_PRODUCTION=%q: productionMode() = true, want false", v)
		}
		if err := verifyWebSessionConfig(); err != nil {
			t.Errorf("OZ_PRODUCTION=%q: boot gate must accept a valid spelling: %v", v, err)
		}
	}
	for _, v := range []string{"prod", "ture", "2", "y", "t", "enabled", "-1"} {
		t.Setenv("OZ_PRODUCTION", v)
		t.Setenv("OZ_WEB_SESSION_TTL", "")
		if !productionMode() {
			t.Errorf("OZ_PRODUCTION=%q: productionMode() must fail closed (true) on an unparseable value", v)
		}
		err := verifyWebSessionConfig()
		if err == nil {
			t.Errorf("OZ_PRODUCTION=%q: boot gate must refuse an unparseable value", v)
		} else if !strings.Contains(err.Error(), "OZ_PRODUCTION") {
			t.Errorf("OZ_PRODUCTION=%q: error must name the variable, got %v", v, err)
		}
	}
}

// stubRandRead replaces the CSPRNG seam for one test.
func stubRandRead(t *testing.T, fn func([]byte) (int, error)) {
	t.Helper()
	orig := randRead
	randRead = fn
	t.Cleanup(func() { randRead = orig })
}

var errRandDown = errors.New("entropy source down (simulated)")

func TestGenerateOtpCode_RandFailureAndRejectionSampling(t *testing.T) {
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })
	if _, err := generateOtpCode(); !errors.Is(err, errRandDown) {
		t.Errorf("generateOtpCode with a dead CSPRNG: err = %v, want the wrapped failure", err)
	}
	if _, err := generateWebToken(); !errors.Is(err, errRandDown) {
		t.Errorf("generateWebToken with a dead CSPRNG: err = %v", err)
	}
	if _, _, err := issueWebSession("tenant-x"); !errors.Is(err, errRandDown) {
		t.Errorf("issueWebSession with a dead CSPRNG: err = %v", err)
	}
	now := time.Now()
	if _, _, err := issueWebSessionContinuing("tenant-x", now, now.Add(time.Hour)); !errors.Is(err, errRandDown) {
		t.Errorf("issueWebSessionContinuing with a dead CSPRNG: err = %v", err)
	}

	// Rejection sampling: a draw at/above 16,000,000 must be redrawn, not
	// folded by modulo (that is the bias the sampler exists to avoid).
	// 0xFFFFFF = 16,777,215 (reject), then 0x00002A = 42 -> "000042".
	draws := [][]byte{{0xFF, 0xFF, 0xFF}, {0x00, 0x00, 0x2A}}
	stubRandRead(t, func(b []byte) (int, error) {
		copy(b, draws[0])
		draws = draws[1:]
		return len(b), nil
	})
	code, err := generateOtpCode()
	if err != nil || code != "000042" {
		t.Errorf("generateOtpCode rejection sampling = %q, %v; want 000042", code, err)
	}
}

func TestOtpStore_SessionLifetimeCapAndExpiry(t *testing.T) {
	store := &otpStore{codes: map[string]*otpCode{}, sessions: map[string]*webSession{}}
	now := time.Now()
	// A successor session must never outlive the absolute deadline it
	// inherits, even when the sliding TTL would run past it.
	absolute := now.Add(time.Minute)
	if got := store.createSessionContinuing("hash-cap", "tenant-1", now.Add(-time.Hour), absolute); !got.Equal(absolute) {
		t.Errorf("createSessionContinuing expiry = %v, want capped at %v", got, absolute)
	}
	// An expired session reports not-ok AND is dropped, so it cannot be
	// revived by a later touch.
	store.sessions["hash-old"] = &webSession{
		tenantID: "tenant-1", createdAt: now.Add(-2 * time.Hour),
		expiresAt: now.Add(-time.Minute), absoluteExpiresAt: now.Add(time.Hour),
	}
	if _, _, _, ok := store.sessionLifetime("hash-old"); ok {
		t.Error("sessionLifetime must refuse an expired session")
	}
	if _, exists := store.sessions["hash-old"]; exists {
		t.Error("sessionLifetime must drop the expired session it refused")
	}
	if _, _, _, ok := store.sessionLifetime("hash-missing"); ok {
		t.Error("sessionLifetime must refuse an unknown session")
	}
}

func TestWindowLimiter_RemainingSecondsEdges(t *testing.T) {
	wl := &windowLimiter{entries: map[string]*windowEntry{}, limit: 3, window: time.Minute}
	if got := wl.remainingSeconds("never-seen"); got != 0 {
		t.Errorf("remainingSeconds(unknown) = %d, want 0", got)
	}
	wl.entries["stale"] = &windowEntry{count: 3, start: time.Now().Add(-2 * time.Minute)}
	if got := wl.remainingSeconds("stale"); got != 0 {
		t.Errorf("remainingSeconds(expired window) = %d, want 0", got)
	}
	wl.entries["live"] = &windowEntry{count: 1, start: time.Now()}
	if got := wl.remainingSeconds("live"); got <= 0 || got > 60 {
		t.Errorf("remainingSeconds(live) = %d, want within (0,60]", got)
	}
}

// The sweep loops are thin ticker wrappers; the tick handling itself is
// what must run the sweep, so it is exercised directly.
func TestSweepLoop_RunsSweepPerTickAndStopsOnClose(t *testing.T) {
	webOtpStore.mu.Lock()
	webOtpStore.codes["expired@example.com"] = &otpCode{
		hash: "x", purpose: purposeLogin, expiresAt: time.Now().Add(-time.Minute),
	}
	webOtpStore.mu.Unlock()

	ticks := make(chan time.Time, 1)
	ticks <- time.Now()
	close(ticks)
	sweepLoop(ticks, webOtpStore.sweep)

	webOtpStore.mu.Lock()
	_, exists := webOtpStore.codes["expired@example.com"]
	webOtpStore.mu.Unlock()
	if exists {
		t.Error("a sweep tick must drop the expired code")
	}
}

func TestSendOTPEmailSMTP_ConfigAndDelivery(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "")
	if err := sendOTPEmailSMTP("owner@example.com", "123456"); err == nil ||
		!strings.Contains(err.Error(), "OZ_SMTP_HOST") {
		t.Errorf("sendOTPEmailSMTP without a host: err = %v, want the not-configured refusal", err)
	}

	addr, captures := runSMTPServer(t, nil, false, testTLSCertPtr(t))
	host, port, err := net.SplitHostPort(addr)
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("OZ_SMTP_HOST", host)
	t.Setenv("OZ_SMTP_PORT", port)
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "") // default sender
	if err := sendOTPEmailSMTP("owner@example.com", "654321"); err != nil {
		t.Fatalf("sendOTPEmailSMTP delivery: %v", err)
	}
	select {
	case cap := <-captures:
		if cap.from != smtpDefaultFrom {
			t.Errorf("from = %q, want the default sender %q", cap.from, smtpDefaultFrom)
		}
		if !strings.Contains(string(cap.data), "654321") {
			t.Errorf("delivered message must carry the code, got %q", cap.data)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("timed out waiting for the OTP email")
	}
}

func TestVerifyOTP_RefusalShapes(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "verifyrefuse001", "verifyrefusekey1", "active")

	// Foreign Origin: 403 before any code is touched.
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/verify-otp",
		`{"email":"verifyrefuse001@example.com","code":"123456"}`, "https://evil.example.com", "")
	if rec.Code != http.StatusForbidden {
		t.Errorf("foreign origin: got %d, want 403", rec.Code)
	}
	// Malformed JSON and malformed fields: 400, never a 401 that would
	// leak account state.
	rec = webRequest(t, se, http.MethodPost, "/api/v1/web/verify-otp", `{not json`, "", "")
	if rec.Code != http.StatusBadRequest {
		t.Errorf("malformed JSON: got %d, want 400", rec.Code)
	}
	for _, body := range []string{
		`{"email":"","code":"123456"}`,
		`{"email":"not-an-email","code":"123456"}`,
		`{"email":"verifyrefuse001@example.com","code":"12345"}`,
		`{"email":"verifyrefuse001@example.com","code":"12345a"}`,
	} {
		rec = webRequest(t, se, http.MethodPost, "/api/v1/web/verify-otp", body, "", "")
		if rec.Code != http.StatusBadRequest {
			t.Errorf("body %s: got %d, want 400", body, rec.Code)
		}
	}
}

func TestVerifyOTP_LockoutAnswers429WithRetryAfter(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "")
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "verifylockout01", "verifylockoutk01", "active")
	email := "verifylockout01@example.com"
	// Drive the escalating lockout to a locked state the same way wrong
	// codes do, then a verify attempt must be refused before the code
	// store is consulted.
	for i := 0; i < 4; i++ {
		recordLoginFailure(email)
	}
	if locked, _ := checkLoginLockout(email); !locked {
		t.Fatal("lockout did not engage after 4 failures")
	}
	webOtpStore.storeCode(email, hashOtpCode("123456"))
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/verify-otp",
		`{"email":"`+email+`","code":"123456"}`, "", "")
	if rec.Code != http.StatusTooManyRequests {
		t.Fatalf("locked-out verify: got %d, want 429: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "retry_after") {
		t.Errorf("429 body must carry retry_after, got %s", rec.Body.String())
	}
	// The correct code must not have been consumed by the refusal.
	if _, ok := webOtpStore.takeCode(email); !ok {
		t.Error("a lockout refusal must not consume the pending code")
	}
}

func TestVerifyOTP_TokenGenerationFailureIs500(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "verifyrandfail1", "verifyrandfailk1", "active")
	email := "verifyrandfail1@example.com"
	webOtpStore.storeCode(email, hashOtpCode("123456"))
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })

	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/verify-otp",
		`{"email":"`+email+`","code":"123456"}`, "", "")
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("dead CSPRNG at session mint: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "token") {
		t.Errorf("a failed mint must not hand out a token: %s", rec.Body.String())
	}
}

func TestRequestOTP_CodeGenerationFailureIs500(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "requestrandfail", "requestrandfailk", "active")
	var sent string
	restore := stubOTPEmail(t, &sent)
	defer restore()
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })

	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/request-otp",
		`{"email":"requestrandfail@example.com"}`, "", "")
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("dead CSPRNG at code mint: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if sent != "" {
		t.Error("no email may be sent when code generation failed")
	}
}

func TestWebSession_DeletedTenantRevokesSession(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	// A live session naming a tenant that no longer exists (deleted
	// account) must answer 401 and drop the session, not 500 or a
	// half-empty profile.
	token, _, err := issueWebSession("tenant-that-is-gone")
	if err != nil {
		t.Fatal(err)
	}
	rec := webRequest(t, se, http.MethodGet, "/api/v1/web/session", "", "", "Bearer "+token)
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("deleted-tenant session: got %d, want 401: %s", rec.Code, rec.Body.String())
	}
	if tenantID := webOtpStore.getSession(hashWebToken(token)); tenantID != "" {
		t.Error("the orphaned session must be revoked")
	}
}

func TestLogout_ForeignOriginRefusedAndSessionKept(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	token, _, err := issueWebSession("tenant-logout")
	if err != nil {
		t.Fatal(err)
	}
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/logout", "",
		"https://evil.example.com", "Bearer "+token)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("foreign-origin logout: got %d, want 403", rec.Code)
	}
	if tenantID := webOtpStore.getSession(hashWebToken(token)); tenantID == "" {
		t.Error("a refused logout must not delete the session (logout CSRF)")
	}
}

func TestMarkEmailVerified_AlreadyVerifiedIsNoOp(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "alreadyverified", "alreadyverifiedk", "active")
	tenant, err := app.FindFirstRecordByData("tenants", "email", "alreadyverified@example.com")
	if err != nil || tenant == nil {
		t.Fatalf("seeded tenant: %v", err)
	}
	tenant.Set("email_verified", true)
	tenant.Set("password_hash", "set-after-verification")
	if err := app.Save(tenant); err != nil {
		t.Fatal(err)
	}
	if err := markEmailVerified(app, tenant); err != nil {
		t.Fatalf("markEmailVerified on a verified tenant: %v", err)
	}
	fresh, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		t.Fatal(err)
	}
	if fresh.GetString("password_hash") != "set-after-verification" {
		t.Error("a password set after verification must never be cleared by a later inbox proof")
	}
}

func TestCreateTenant_SaveFailureSurfaces(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	// An address PocketBase's email field rejects: the save fails and no
	// existing row can be handed back, so the error must surface rather
	// than a nil tenant with a nil error.
	tenant, err := createTenant(app, "not-an-email", "")
	if err == nil || tenant != nil {
		t.Errorf("createTenant(invalid email) = %v, %v; want nil tenant and an error", tenant, err)
	}
}

func TestSubscriptionSummary_PausedWithoutDatesIsNull(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "pausednodates01", "pausednodatesk01", "active")
	tenant, err := app.FindFirstRecordByData("tenants", "email", "pausednodates01@example.com")
	if err != nil || tenant == nil {
		t.Fatalf("seeded tenant: %v", err)
	}
	subCol, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		t.Fatal(err)
	}
	sub := core.NewRecord(subCol)
	sub.Set("tenant_id", tenant.Id)
	sub.Set("tier_key", "pro")
	sub.Set("status", "paused") // paused_at/paused_until deliberately unset
	sub.Set("max_stores", 3)
	sub.Set("max_pos_instances", 5)
	sub.Set("signature", "test")
	sub.Set("signed_payload", "{}")
	sub.Set("starts_at", "2026-01-01T00:00:00Z")
	sub.Set("expires_at", "2027-01-01T00:00:00Z")
	if err := app.Save(sub); err != nil {
		t.Fatal(err)
	}
	summary, ok := subscriptionSummary(app, tenant.Id).(map[string]any)
	if !ok {
		t.Fatalf("subscriptionSummary = %T, want a map", subscriptionSummary(app, tenant.Id))
	}
	if summary["pausedAt"] != nil || summary["paused_until"] != nil {
		t.Errorf("paused without dates must serialize as null, got %v / %v",
			summary["pausedAt"], summary["paused_until"])
	}
}

func TestSendOTPEmailSMTP_DefaultPort(t *testing.T) {
	// Unset OZ_SMTP_PORT defaults to 587: against a closed loopback the
	// dial error must name :587, proving the default was applied.
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "")
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	t.Setenv("OZ_SMTP_FROM", "")
	err := sendOTPEmailSMTP("owner@example.com", "123456")
	if err == nil || !strings.Contains(err.Error(), "127.0.0.1:587") {
		t.Errorf("default-port send: err = %v, want a dial failure naming :587", err)
	}
}

func TestRequestOTP_RegistrationFailureIs500(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	var sent string
	restore := stubOTPEmail(t, &sent)
	defer restore()
	// Simulate the tenants table being unavailable at self-signup time:
	// registration cannot persist, so the answer is a generic 500 and
	// no code is emailed for an account that does not exist.
	if _, err := app.DB().NewQuery("DROP TABLE tenants").Execute(); err != nil {
		t.Fatalf("drop tenants: %v", err)
	}
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/request-otp",
		`{"email":"newcomer@example.com"}`, "", "")
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("registration failure: got %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if sent != "" {
		t.Error("no code may be emailed when registration failed")
	}
}

func TestVerifyOTP_MarkVerifiedFailureStillIssuesSession(t *testing.T) {
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "markfailtenant1", "markfailtenantk1", "active")
	email := "markfailtenant1@example.com"
	webOtpStore.storeCode(email, hashOtpCode("123456"))
	// Persistence of email_verified fails: best-effort by design, the
	// session must still issue (the next verify re-runs the marking).
	app.OnRecordUpdateExecute("tenants").BindFunc(func(e *core.RecordEvent) error {
		return errors.New("forced tenant save failure")
	})
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/verify-otp",
		`{"email":"`+email+`","code":"123456"}`, "", "")
	if rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), "token") {
		t.Fatalf("mark-verified failure must not block the session: %d %s",
			rec.Code, rec.Body.String())
	}
}
