package main

// Remaining plain-decoder census: after the admin (a0a400a12) and
// tenant money/time doors (eb667c0fa) went strict, these request-body
// decoders still resolved duplicate keys last-wins, silently ignored
// unknown fields, and accepted trailing JSON after the object. Every
// endpoint below mutates state, issues or delivers a credential, sets
// a password, or forwards a message, so a body that says two things
// must refuse 400 before any of that happens — exactly like a
// malformed body. Legitimate producers (Rust client, website forms,
// Worker BFF) send only the struct fields.
//
// Deliberate exceptions pinned elsewhere / reported, not changed here:
// /license/status tolerates unknown fields for forward compatibility
// (status_body_refusal_test.go) but must still refuse duplicate keys,
// because its body carries side-effecting revoke intent; provider
// webhooks (Paddle/Midtrans) are signature-verified over the raw body
// and must tolerate provider-added fields; /license/attest tolerates
// extra fields by design (they are never signed, pinned in
// attest_test.go) and holds no state, so it is left plain.

import (
	"net/http"
	"testing"
	"time"
)

func TestRemainingDecoders_DuplicateUnknownTrailingRefuse400(t *testing.T) {
	t.Setenv("OZ_GOOGLE_CLIENT_ID", "client-abc")
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	const tenantID = "strictbodyten01" // 15 chars
	const apiKey = "strict-key-0001"
	const machineID = "aaaa00000000077"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedMachine(t, app, machineID, tenantID)

	const sessionToken = "strict-session-token-0001"
	// auth: "" none, "api" tenant api key, "session" web session.
	cases := []struct {
		name, path, auth, body string
	}{
		// Trial claim: registers the fingerprint, decides trial window.
		{"trial dup", "/api/v1/license/trial", "", `{"hardware_fingerprint":"aaaa00000000001","hardware_fingerprint":"bbbb00000000002","platform":"linux","app_version":"1.0"}`},
		{"trial unknown", "/api/v1/license/trial", "", `{"hardware_fingerprint":"aaaa00000000001","platform":"linux","app_version":"1.0","days":365}`},
		{"trial trailing", "/api/v1/license/trial", "", `{"hardware_fingerprint":"aaaa00000000001","platform":"linux","app_version":"1.0"} {"trial_vertical":"enterprise_referral"}`},
		// Recover: mails a recovery code on email+key proof.
		{"recover dup", "/api/v1/license/recover", "", `{"email":"nobody@example.com","email":"strictbodyten01@example.com","key":"OZ-PRO-XXXX"}`},
		{"recover unknown", "/api/v1/license/recover", "", `{"email":"strictbodyten01@example.com","key":"OZ-PRO-XXXX","tenant_id":"x"}`},
		{"recover trailing", "/api/v1/license/recover", "", `{"email":"strictbodyten01@example.com","key":"OZ-PRO-XXXX"} {"email":"other@example.com"}`},
		// Contact: forwards the message; honeypot field included.
		{"contact dup", "/api/v1/web/contact", "", `{"name":"A","email":"a@example.com","message":"first message here","message":"second message here"}`},
		{"contact unknown", "/api/v1/web/contact", "", `{"name":"A","email":"a@example.com","message":"a real message here","channel":"urgent"}`},
		{"contact trailing", "/api/v1/web/contact", "", `{"name":"A","email":"a@example.com","message":"a real message here"} {"message":"second"}`},
		// Pairing start: creates a claimable session.
		{"pairing start dup", "/api/v1/pairing/start", "", `{"machine_id":"` + machineID + `","machine_id":"bbbb00000000002","device_name":"till"}`},
		{"pairing start unknown", "/api/v1/pairing/start", "", `{"machine_id":"` + machineID + `","device_name":"till","tenant_id":"x"}`},
		{"pairing start trailing", "/api/v1/pairing/start", "", `{"machine_id":"` + machineID + `","device_name":"till"} {"machine_id":"bbbb00000000002"}`},
		// Desktop link (Google): start binds state, consume issues the
		// sync-terminal credential.
		{"link google start dup", "/api/v1/desktop/link/google/start", "api", `{"machine_id":"` + machineID + `","machine_id":"bbbb00000000002","code_verifier":"v","state":"s","redirect_uri":"http://127.0.0.1/cb"}`},
		{"link google start unknown", "/api/v1/desktop/link/google/start", "api", `{"machine_id":"` + machineID + `","code_verifier":"v","state":"s","redirect_uri":"http://127.0.0.1/cb","tenant_id":"x"}`},
		{"link google start trailing", "/api/v1/desktop/link/google/start", "api", `{"machine_id":"` + machineID + `","code_verifier":"v","state":"s","redirect_uri":"http://127.0.0.1/cb"} {"pre_activation":true}`},
		{"link consume dup", "/api/v1/desktop/link/consume", "api", `{"link_code":"bogus-code","link_code":"other-code","machine_id":"` + machineID + `"}`},
		{"link consume unknown", "/api/v1/desktop/link/consume", "api", `{"link_code":"bogus-code","machine_id":"` + machineID + `","tenant_id":"x"}`},
		{"link consume trailing", "/api/v1/desktop/link/consume", "api", `{"link_code":"bogus-code","machine_id":"` + machineID + `"} {"pre_activation":true}`},
		// Desktop link (email): request mails a code, consume spends it.
		{"link email request dup", "/api/v1/desktop/link/email/request", "api", `{"machine_id":"` + machineID + `","email":"other@example.com","email":"strictbodyten01@example.com"}`},
		{"link email request unknown", "/api/v1/desktop/link/email/request", "api", `{"machine_id":"` + machineID + `","email":"strictbodyten01@example.com","tenant_id":"x"}`},
		{"link email request trailing", "/api/v1/desktop/link/email/request", "api", `{"machine_id":"` + machineID + `","email":"strictbodyten01@example.com"} {"email":"other@example.com"}`},
		{"link email consume dup", "/api/v1/desktop/link/email/consume", "api", `{"machine_id":"` + machineID + `","code":"000000","code":"123456"}`},
		{"link email consume unknown", "/api/v1/desktop/link/email/consume", "api", `{"machine_id":"` + machineID + `","code":"123456","tenant_id":"x"}`},
		{"link email consume trailing", "/api/v1/desktop/link/email/consume", "api", `{"machine_id":"` + machineID + `","code":"123456"} {"code":"000000"}`},
		// Web account doors: register/login/set/reset/OTP issue
		// sessions or set passwords.
		{"register dup", "/api/v1/web/register", "", `{"email":"new@example.com","email":"other@example.com","password":"Str0ng!pass","password_confirm":"Str0ng!pass"}`},
		{"register unknown", "/api/v1/web/register", "", `{"email":"new@example.com","password":"Str0ng!pass","password_confirm":"Str0ng!pass","tier":"pro"}`},
		{"register trailing", "/api/v1/web/register", "", `{"email":"new@example.com","password":"Str0ng!pass","password_confirm":"Str0ng!pass"} {"email":"other@example.com"}`},
		{"login dup", "/api/v1/web/login", "", `{"email":"strictbodyten01@example.com","email":"other@example.com","password":"whatever1!"}`},
		{"login unknown", "/api/v1/web/login", "", `{"email":"strictbodyten01@example.com","password":"whatever1!","tenant_id":"x"}`},
		{"login trailing", "/api/v1/web/login", "", `{"email":"strictbodyten01@example.com","password":"whatever1!"} {"email":"other@example.com"}`},
		{"set-password dup", "/api/v1/web/set-password", "session", `{"password":"Str0ng!pass","password":"An0ther!pass","password_confirm":"An0ther!pass"}`},
		{"set-password unknown", "/api/v1/web/set-password", "session", `{"password":"Str0ng!pass","password_confirm":"Str0ng!pass","email":"other@example.com"}`},
		{"set-password trailing", "/api/v1/web/set-password", "session", `{"password":"Str0ng!pass","password_confirm":"Str0ng!pass"} {"password":"An0ther!pass"}`},
		{"reset request dup", "/api/v1/web/request-password-reset", "", `{"email":"strictbodyten01@example.com","email":"other@example.com"}`},
		{"reset request unknown", "/api/v1/web/request-password-reset", "", `{"email":"strictbodyten01@example.com","tenant_id":"x"}`},
		{"reset request trailing", "/api/v1/web/request-password-reset", "", `{"email":"strictbodyten01@example.com"} {"email":"other@example.com"}`},
		{"reset dup", "/api/v1/web/reset-password", "", `{"email":"strictbodyten01@example.com","code":"000000","code":"123456","password":"Str0ng!pass","password_confirm":"Str0ng!pass"}`},
		{"reset unknown", "/api/v1/web/reset-password", "", `{"email":"strictbodyten01@example.com","code":"123456","password":"Str0ng!pass","password_confirm":"Str0ng!pass","tenant_id":"x"}`},
		{"reset trailing", "/api/v1/web/reset-password", "", `{"email":"strictbodyten01@example.com","code":"123456","password":"Str0ng!pass","password_confirm":"Str0ng!pass"} {"code":"000000"}`},
		{"otp request dup", "/api/v1/web/request-otp", "", `{"email":"strictbodyten01@example.com","email":"other@example.com"}`},
		{"otp request unknown", "/api/v1/web/request-otp", "", `{"email":"strictbodyten01@example.com","tenant_id":"x"}`},
		{"otp request trailing", "/api/v1/web/request-otp", "", `{"email":"strictbodyten01@example.com"} {"email":"other@example.com"}`},
		{"otp verify dup", "/api/v1/web/verify-otp", "", `{"email":"strictbodyten01@example.com","code":"000000","code":"123456"}`},
		{"otp verify unknown", "/api/v1/web/verify-otp", "", `{"email":"strictbodyten01@example.com","code":"123456","tenant_id":"x"}`},
		{"otp verify trailing", "/api/v1/web/verify-otp", "", `{"email":"strictbodyten01@example.com","code":"123456"} {"code":"000000"}`},
	}

	pairingBefore := func() int {
		globalPairingStore.mu.Lock()
		defer globalPairingStore.mu.Unlock()
		return len(globalPairingStore.byCode)
	}()

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			resetRateLimiters()
			auth := ""
			switch tc.auth {
			case "api":
				auth = "Bearer " + apiKey
			case "session":
				webOtpStore.createSession(hashWebToken(sessionToken), tenantID)
				auth = "Bearer " + sessionToken
			}
			rec := doJSON(mux, http.MethodPost, tc.path, auth, tc.body)
			if rec.Code != http.StatusBadRequest {
				t.Errorf("%s body %s: got %d, want 400 (%s)", tc.path, tc.body, rec.Code, rec.Body.String())
			}
		})
	}

	// No refused body mutated anything: no trial claim was recorded
	// and no pairing session was created.
	if n := countRecords(t, app, "trial_claims"); n != 0 {
		t.Errorf("refused trial bodies recorded %d claims, want 0", n)
	}
	globalPairingStore.mu.Lock()
	pairingAfter := len(globalPairingStore.byCode)
	globalPairingStore.mu.Unlock()
	if pairingAfter != pairingBefore {
		t.Errorf("refused pairing-start bodies created sessions: %d -> %d", pairingBefore, pairingAfter)
	}
}

// Pairing claim/poll and exchange-consume carry live credentials, so
// the refused body must also leave the credential unspent: a
// duplicate-key claim naming a bogus code first and the real code
// second must not claim, and a refused exchange must not burn the
// one-time code.
func TestCredentialDoors_DuplicateUnknownTrailingRefuseAndDoNotSpend(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	const tenantID = "strictcredten01" // 15 chars
	const apiKey = "strict-cred-key1"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")

	const sessionToken = "strict-cred-session-01"
	newPairing := func(code, token string) {
		t.Helper()
		if !globalPairingStore.put(&pairingSession{
			Code: code, PollToken: token, MachineID: "aaaa00000000077",
			CreatedAt: time.Now(), ExpiresAt: time.Now().Add(time.Hour),
			Status: "pending",
		}) {
			t.Fatal("pairing store full")
		}
	}

	claimBodies := []struct{ name, code, token, body string }{
		{"claim dup", "STRC-0001", "strict-poll-token-claim-dup", `{"code":"BOGU-0000","code":"STRC-0001"}`},
		{"claim unknown", "STRC-0002", "strict-poll-token-claim-unk", `{"code":"STRC-0002","terminal_id":"someone-else"}`},
		{"claim trailing", "STRC-0003", "strict-poll-token-claim-tra", `{"code":"STRC-0003"} {"code":"BOGU-0000"}`},
	}
	for _, tc := range claimBodies {
		t.Run(tc.name, func(t *testing.T) {
			resetRateLimiters()
			webOtpStore.createSession(hashWebToken(sessionToken), tenantID)
			newPairing(tc.code, tc.token)
			rec := doJSON(mux, http.MethodPost, "/api/v1/pairing/claim", "Bearer "+sessionToken, tc.body)
			if rec.Code != http.StatusBadRequest {
				t.Errorf("claim body %s: got %d, want 400 (%s)", tc.body, rec.Code, rec.Body.String())
			}
			if s, ok := globalPairingStore.getByToken(tc.token); !ok || s.Status != "pending" {
				t.Errorf("refused claim left session status %q (found %v), want pending", s.Status, ok)
			}
		})
	}

	pollBodies := []struct{ name, code, token, body string }{
		{"poll dup", "STRP-0001", "strict-poll-token-poll-dup1", `{"poll_token":"bogus-token","poll_token":"strict-poll-token-poll-dup1"}`},
		{"poll unknown", "STRP-0002", "strict-poll-token-poll-unk1", `{"poll_token":"strict-poll-token-poll-unk1","tenant_id":"x"}`},
		{"poll trailing", "STRP-0003", "strict-poll-token-poll-tra1", `{"poll_token":"strict-poll-token-poll-tra1"} {"poll_token":"bogus-token"}`},
	}
	for _, tc := range pollBodies {
		t.Run(tc.name, func(t *testing.T) {
			resetRateLimiters()
			newPairing(tc.code, tc.token)
			rec := doJSON(mux, http.MethodPost, "/api/v1/pairing/poll", "", tc.body)
			if rec.Code != http.StatusBadRequest {
				t.Errorf("poll body %s: got %d, want 400 (%s)", tc.body, rec.Code, rec.Body.String())
			}
		})
	}

	for _, tc := range []struct{ name, bodyFmt string }{
		{"exchange dup", `{"code":"bogus-code-that-is-long-enough-0000","code":"%s"}`},
		{"exchange unknown", `{"code":"%s","tenant_id":"x"}`},
		{"exchange trailing", `{"code":"%s"} {"code":"bogus-code-that-is-long-enough-0000"}`},
	} {
		t.Run(tc.name, func(t *testing.T) {
			resetRateLimiters()
			now := time.Now()
			code, err := webExchangeStore.mint(tenantID, "", now, now.Add(time.Hour))
			if err != nil {
				t.Fatalf("mint exchange code: %v", err)
			}
			body := tc.bodyFmt
			// Splice the minted code in without fmt quoting surprises.
			for i := 0; i+1 < len(body); i++ {
				if body[i] == '%' && body[i+1] == 's' {
					body = body[:i] + code + body[i+2:]
					break
				}
			}
			rec := doJSON(mux, http.MethodPost, "/api/v1/web/exchange-consume", "", body)
			if rec.Code != http.StatusBadRequest {
				t.Errorf("exchange body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
			}
			if webExchangeStore.peek(code) == nil {
				t.Error("refused exchange body burned the one-time code")
			}
		})
	}
}

// /license/status keeps tolerating unknown fields (forward
// compatibility, pinned in status_body_refusal_test.go), but a
// duplicate key is two instructions: {"revoke":false,"revoke":true}
// or a duplicated machine_id must refuse before the revoke side
// effect, not resolve last-wins.
func TestStatus_DuplicateKeyBodyRefusesAndDoesNotRevoke(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()

	const tenantID = "strictstatten01" // 15 chars
	const apiKey = "strict-stat-key1"
	const machineID = "aaaa00000000088"
	seedTenant(t, app, tenantID, apiKey, "active")
	seedSubscription(t, app, tenantID, "pro", "active")
	seedMachine(t, app, machineID, tenantID)

	bodies := []string{
		`{"machine_id":"bbbb00000000002","machine_id":"` + machineID + `","revoke":true}`,
		`{"machine_id":"` + machineID + `","revoke":false,"revoke":true}`,
	}
	for _, body := range bodies {
		resetRateLimiters()
		rec := doJSON(mux, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("status body %s: got %d, want 400 (%s)", body, rec.Code, rec.Body.String())
		}
	}
	machine, err := app.FindFirstRecordByData("tenant_machines", "machine_id", machineID)
	if err != nil {
		t.Fatalf("machine lookup: %v", err)
	}
	if !machine.GetDateTime("revoked_at").IsZero() {
		t.Error("duplicate-key status body revoked the machine")
	}

	// Control: unknown fields stay tolerated.
	resetRateLimiters()
	rec := doJSON(mux, http.MethodPost, "/api/v1/license/status", "Bearer "+apiKey, `{"future_field":1}`)
	if rec.Code != http.StatusOK {
		t.Errorf("unknown-field control: got %d, want 200 (%s)", rec.Code, rec.Body.String())
	}
}
