package main

import (
	"net/http"
	"strings"
	"testing"
)

// PADDLE_ENABLED=false is the declared ID-only-beta mode (G4): boot must
// succeed with no Paddle secret/tiers at all, and the webhook must fail
// safe instead of provisioning.
func TestPaddleDisabled_BootPassesWithoutSecretOrTiers(t *testing.T) {
	t.Setenv("PADDLE_ENABLED", "false")
	t.Setenv("PADDLE_WEBHOOK_SECRET", "")
	t.Setenv("PADDLE_PRICE_TIERS", "")
	if err := verifyPaddleConfig(); err != nil {
		t.Fatalf("disabled Paddle must boot without secret/tiers: %v", err)
	}
}

func TestPaddleDisabled_WebhookRefuses503(t *testing.T) {
	resetPaddleDedup()
	t.Setenv("PADDLE_ENABLED", "false")
	t.Setenv("PADDLE_WEBHOOK_SECRET", "test-webhook-secret")
	t.Setenv("PADDLE_PRICE_TIERS", "pri_test_pro:pro:year")
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	rec := sendPaddleEvent(t, se, subEventBody("subscription.created", "evt_disabled_001", "sub_disabled_001", "active"))
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("disabled webhook: got %d, want 503: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "disabled") {
		t.Errorf("disabled webhook body should say disabled: %s", rec.Body.String())
	}
}

// Partial/misconfigured config stays fatal even when disabled: a malformed
// tier map is an operator typo that must not silently ride along to
// enablement day.
func TestPaddleDisabled_MalformedTiersStillFatal(t *testing.T) {
	t.Setenv("PADDLE_ENABLED", "false")
	t.Setenv("PADDLE_PRICE_TIERS", "pro_01abc:plus:month")
	if err := verifyPaddleConfig(); err == nil {
		t.Fatal("malformed PADDLE_PRICE_TIERS must fail boot even when disabled")
	}
}

func TestPaddleEnabled_GarbageSwitchFatal(t *testing.T) {
	t.Setenv("PADDLE_ENABLED", "maybe")
	t.Setenv("PADDLE_WEBHOOK_SECRET", "test-webhook-secret")
	t.Setenv("PADDLE_PRICE_TIERS", "pri_test_pro:pro:year")
	if err := verifyPaddleConfig(); err == nil {
		t.Fatal("unparseable PADDLE_ENABLED must fail boot")
	}
}

// Enabled (explicit true, and unset for existing deploys) keeps the old
// fail-fast gates exactly.
func TestPaddleEnabled_ExplicitTrueKeepsGates(t *testing.T) {
	t.Setenv("PADDLE_ENABLED", "true")
	t.Setenv("PADDLE_WEBHOOK_SECRET", "")
	t.Setenv("PADDLE_PRICE_TIERS", "")
	if err := verifyPaddleConfig(); err == nil {
		t.Fatal("enabled Paddle without secret/tiers must fail boot")
	}
	t.Setenv("PADDLE_WEBHOOK_SECRET", "test-webhook-secret")
	t.Setenv("PADDLE_PRICE_TIERS", "pri_test_pro:pro:year")
	if err := verifyPaddleConfig(); err != nil {
		t.Fatalf("enabled Paddle with real pri_ tiers must pass: %v", err)
	}
}

func TestHealth_PaddleStatus_Disabled(t *testing.T) {
	t.Setenv("PADDLE_ENABLED", "false")
	t.Setenv("PADDLE_WEBHOOK_SECRET", "")
	t.Setenv("PADDLE_PRICE_TIERS", "")
	status := paddleHealthStatus()
	if status["enabled"] != false {
		t.Errorf("health paddle.enabled = %v, want false", status["enabled"])
	}
	if status["error"] != "" {
		t.Errorf("disabled health must not report an error, got %q", status["error"])
	}
}
