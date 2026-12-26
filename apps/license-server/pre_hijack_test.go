package main

// Regression tests for account pre-hijack: /web/register created an active
// tenant with an attacker-chosen password and email_verified=false, and
// /web/login never checked verification, so registering a victim's email
// gave the attacker a working credential that survived the victim later
// proving inbox ownership via OTP/Google. Contract now: password login is
// refused (generic 401) while unverified, and first inbox proof clears any
// pre-verification password hash; the owner sets a password from the
// verified session.

import (
	"encoding/json"
	"net/http"
	"testing"
)

func TestPreHijack_UnverifiedPasswordLoginRefusedAndProofKillsPassword(t *testing.T) {
	t.Setenv("LOGIN_LOCKOUT_DISABLED", "1")
	resetRateLimiters()
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	var sentCode string
	restore := stubOTPEmail(t, &sentCode)
	defer restore()

	// Attacker registers the victim's email with their own password.
	rec := webRequest(t, se, http.MethodPost, "/api/v1/web/register",
		`{"email":"prehijack@example.com","password":"AttackerPw!1"}`,
		"http://localhost:4321", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("register expected 200, got %d: %s", rec.Code, rec.Body.String())
	}

	// The unverified credential must not authenticate.
	rec = webRequest(t, se, http.MethodPost, "/api/v1/web/login",
		`{"email":"prehijack@example.com","password":"AttackerPw!1"}`,
		"http://localhost:4321", "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("unverified password login: expected generic 401, got %d: %s", rec.Code, rec.Body.String())
	}

	// Victim proves inbox ownership with the emailed code.
	if sentCode == "" {
		t.Fatal("no confirmation code captured")
	}
	rec = webRequest(t, se, http.MethodPost, "/api/v1/web/verify-otp",
		`{"email":"prehijack@example.com","code":"`+sentCode+`"}`,
		"http://localhost:4321", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("verify-otp expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	var resp struct {
		Token string `json:"token"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil || resp.Token == "" {
		t.Fatalf("verify-otp should issue a session token: %v %s", err, rec.Body.String())
	}

	tenant, err := app.FindFirstRecordByData("tenants", "email", "prehijack@example.com")
	if err != nil || tenant == nil {
		t.Fatalf("tenant should exist: %v", err)
	}
	if !tenant.GetBool("email_verified") {
		t.Error("expected email_verified=true after inbox proof")
	}
	if tenant.GetString("password_hash") != "" {
		t.Error("first inbox proof must clear the pre-verification password hash")
	}

	// Attacker password stays dead after verification.
	rec = webRequest(t, se, http.MethodPost, "/api/v1/web/login",
		`{"email":"prehijack@example.com","password":"AttackerPw!1"}`,
		"http://localhost:4321", "")
	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("pre-verification password after proof: expected 401, got %d: %s", rec.Code, rec.Body.String())
	}

	// Owner sets a password from the verified session; login then works.
	rec = webRequest(t, se, http.MethodPost, "/api/v1/web/set-password",
		`{"password":"OwnerChosen!2","password_confirm":"OwnerChosen!2"}`,
		"http://localhost:4321", "Bearer "+resp.Token)
	if rec.Code != http.StatusOK {
		t.Fatalf("set-password expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	rec = webRequest(t, se, http.MethodPost, "/api/v1/web/login",
		`{"email":"prehijack@example.com","password":"OwnerChosen!2"}`,
		"http://localhost:4321", "")
	if rec.Code != http.StatusOK {
		t.Fatalf("login with owner-set password expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
}
