package main

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

// Env-configured base URLs decide where credentials and PII are sent
// (Midtrans server key, Paddle API key, Discord support messages, the
// sync x-admin-key). An arbitrary env-named origin must never receive
// them: vendor bases are exact-host https allowlists, the sync service
// is https (or http only to a loopback/private/link-local literal),
// and the only http allowance for vendor/Discord URLs is loopback,
// which exists for httptest stubs and local fakes — never public http.

func TestValidatedVendorBaseURL_Allowlist(t *testing.T) {
	hosts := []string{"app.midtrans.com", "app.sandbox.midtrans.com"}
	ok := map[string]string{
		"https://app.midtrans.com":          "https://app.midtrans.com",
		"https://app.sandbox.midtrans.com/": "https://app.sandbox.midtrans.com",
		"https://APP.MIDTRANS.COM":          "https://app.midtrans.com",
		"https://app.midtrans.com:443":      "https://app.midtrans.com",
		"  https://app.midtrans.com  ":      "https://app.midtrans.com",
		"http://127.0.0.1:18080":            "http://127.0.0.1:18080",
		"http://localhost:18080/":           "http://localhost:18080",
		"http://[::1]:18080":                "http://[::1]:18080",
		"https://127.0.0.1:8443":            "https://127.0.0.1:8443",
	}
	for raw, want := range ok {
		if got, valid := validatedVendorBaseURL(raw, hosts...); !valid || got != want {
			t.Errorf("validatedVendorBaseURL(%q) = (%q, %v), want (%q, true)", raw, got, valid, want)
		}
	}
	bad := []string{
		"",
		"app.midtrans.com",
		"http://app.midtrans.com",
		"https://evil.example",
		"https://app.midtrans.com.evil.example",
		"https://evilapp.midtrans.com",
		"https://app.midtrans.com@evil.example",
		"https://user:pass@app.midtrans.com",
		"https://app.midtrans.com:8443",
		"https://app.midtrans.com:0443",
		"https://app.midtrans.com:0",
		"https://app.midtrans.com:65536",
		"https://app.midtrans.com/snap",
		"https://app.midtrans.com?x=1",
		"https://app.midtrans.com#frag",
		"https://app.midtrans.com.",
		"http://203.0.113.10:18080",
		"http://192.168.1.10:18080",
		"http://10.0.0.5:18080",
		"ftp://app.midtrans.com",
		"https://app.midtrans.com\\@evil.example",
	}
	for _, raw := range bad {
		if got, valid := validatedVendorBaseURL(raw, hosts...); valid {
			t.Errorf("validatedVendorBaseURL(%q) = (%q, true), want refusal", raw, got)
		}
	}
}

func TestValidatedDiscordWebhookURL(t *testing.T) {
	ok := []string{
		"https://discord.com/api/webhooks/123456789/abcDEF-123_456.xyz",
		"https://discord.com/api/v10/webhooks/123456789/abcDEF-123_456",
		"http://127.0.0.1:18080",
		"http://localhost:18080/",
	}
	for _, raw := range ok {
		if got, valid := validatedDiscordWebhookURL(raw); !valid || got != strings.TrimSuffix(raw, "/") {
			t.Errorf("validatedDiscordWebhookURL(%q) = (%q, %v), want accepted unchanged", raw, got, valid)
		}
	}
	bad := []string{
		"",
		"https://evil.example/api/webhooks/123/token",
		"https://discord.com.evil.example/api/webhooks/123/token",
		"http://discord.com/api/webhooks/123/token",
		"https://discord.com/api/webhooks/123",
		"https://discord.com/api/webhooks/abc/token",
		"https://discord.com/api/webhooks/123/token/extra",
		"https://discord.com/api/webhooks/123/..",
		"https://discord.com/api/webhooks/123/.",
		"https://discord.com/channels/123/token",
		"https://discord.com/api/webhooks/123/token?wait=true",
		"https://discord.com:8443/api/webhooks/123/token",
		"https://user@discord.com/api/webhooks/123/token",
		"http://203.0.113.10/api/webhooks/123/token",
	}
	for _, raw := range bad {
		if got, valid := validatedDiscordWebhookURL(raw); valid {
			t.Errorf("validatedDiscordWebhookURL(%q) = (%q, true), want refusal", raw, got)
		}
	}
}

func TestValidatedSyncBaseURL(t *testing.T) {
	ok := map[string]string{
		"https://sync.example.com":          "https://sync.example.com",
		"https://license.kasir.mu":          "https://license.kasir.mu",
		"https://sync.example.com:8443/pfx": "https://sync.example.com:8443/pfx",
		"http://127.0.0.1:3099":             "http://127.0.0.1:3099",
		"http://localhost:3099/":            "http://localhost:3099",
		"http://10.0.0.5:3099":              "http://10.0.0.5:3099",
		"http://172.16.0.5:3099":            "http://172.16.0.5:3099",
		"http://192.168.1.5:3099":           "http://192.168.1.5:3099",
		"http://[fd00::5]:3099":             "http://[fd00::5]:3099",
		"http://169.254.1.5:3099":           "http://169.254.1.5:3099",
		"http://[fe80::5]:3099":             "http://[fe80::5]:3099",
	}
	for raw, want := range ok {
		if got, valid := validatedSyncBaseURL(raw); !valid || got != want {
			t.Errorf("validatedSyncBaseURL(%q) = (%q, %v), want (%q, true)", raw, got, valid, want)
		}
	}
	bad := []string{
		"",
		"http://sync.example.com",
		"http://203.0.113.10:3099",
		"http://100.64.0.1:3099",
		"https://user:pass@sync.example.com",
		"https://sync.example.com?x=1",
		"https://sync.example.com#frag",
		"ftp://sync.example.com",
		"sync.example.com",
		"https://sync.example.com:0443",
		"http://127.0.0.1:03099",
		"https://sync.example.com:99999999999999999999",
		"https://sync.example.com/pfx/../admin",
		"https://sync.example.com/./pfx",
	}
	for _, raw := range bad {
		if got, valid := validatedSyncBaseURL(raw); valid {
			t.Errorf("validatedSyncBaseURL(%q) = (%q, true), want refusal", raw, got)
		}
	}
}

func TestValidatedSiteAndGoogleRedirectURLs(t *testing.T) {
	for raw, want := range map[string]string{
		"https://kasir.mu":           "https://kasir.mu",
		"https://dashboard.kasir.mu": "https://dashboard.kasir.mu",
		"https://ozpos.my.id/":       "https://ozpos.my.id",
		"http://localhost:4321":      "http://localhost:4321",
		"http://127.0.0.1:4321":      "http://127.0.0.1:4321",
	} {
		if got, valid := validatedSiteURL(raw); !valid || got != want {
			t.Errorf("validatedSiteURL(%q) = (%q, %v), want (%q, true)", raw, got, valid, want)
		}
	}
	for _, raw := range []string{
		"https://evil.example", "http://kasir.mu", "https://kasir.mu.evil.example",
		"https://kasir.mu/path", "https://kasir.mu?next=/x", "https://user@kasir.mu",
	} {
		if got, valid := validatedSiteURL(raw); valid {
			t.Errorf("validatedSiteURL(%q) = (%q, true), want refusal", raw, got)
		}
	}

	for _, raw := range []string{
		"https://license.kasir.mu/api/v1/web/oauth/google/callback",
		"https://license.ozpos.my.id/api/v1/web/oauth/google/callback",
		"http://localhost:8080/api/v1/web/oauth/google/callback",
		"http://127.0.0.1:8080/api/v1/web/oauth/google/callback",
	} {
		if got, valid := validatedGoogleRedirectURI(raw); !valid || got != raw {
			t.Errorf("validatedGoogleRedirectURI(%q) = (%q, %v), want accepted unchanged", raw, got, valid)
		}
	}
	for _, raw := range []string{
		"https://evil.example/api/v1/web/oauth/google/callback",
		"https://license.kasir.mu.evil.example/api/v1/web/oauth/google/callback",
		"https://kasir.mu/api/v1/web/oauth/google/callback",
		"http://license.kasir.mu/api/v1/web/oauth/google/callback",
		"https://license.kasir.mu/api/v1/desktop/link/google/callback",
		"https://license.kasir.mu/api/v1/web/oauth/google/callback?x=1",
		"https://license.kasir.mu:8443/api/v1/web/oauth/google/callback",
	} {
		if got, valid := validatedGoogleRedirectURI(raw); valid {
			t.Errorf("validatedGoogleRedirectURI(%q) = (%q, true), want refusal", raw, got)
		}
	}
}

// Wiring: an invalid env value fails closed on each caller's existing
// error/empty path instead of sending the credential/PII there.

func TestMidtransEnvURLsFailClosed(t *testing.T) {
	t.Setenv("MIDTRANS_SNAP_URL", "https://evil.example")
	t.Setenv("MIDTRANS_API_URL", "")
	if got, ok := midtransSnapURL(); ok || got != "" {
		t.Errorf("midtransSnapURL with evil env = (%q, %v), want refusal", got, ok)
	}
	if got, ok := midtransAPIURL(); ok || got != "" {
		t.Errorf("midtransAPIURL derived from evil snap env = (%q, %v), want refusal", got, ok)
	}
	t.Setenv("MIDTRANS_SERVER_KEY", "test-server-key")
	if _, err := createMidtransSnapHTTP(midtransSnapCharge{OrderID: "OZ-TEST", GrossAmount: "49000"}); err == nil || !strings.Contains(err.Error(), "MIDTRANS_SNAP_URL") {
		t.Errorf("createMidtransSnapHTTP with evil snap env err = %v, want MIDTRANS_SNAP_URL refusal", err)
	}

	t.Setenv("MIDTRANS_SNAP_URL", "https://app.sandbox.midtrans.com")
	if got, ok := midtransAPIURL(); !ok || got != "https://api.sandbox.midtrans.com" {
		t.Errorf("sandbox-derived midtransAPIURL = (%q, %v), want sandbox API", got, ok)
	}
	t.Setenv("MIDTRANS_API_URL", "https://evil.example")
	if got, ok := midtransAPIURL(); ok || got != "" {
		t.Errorf("midtransAPIURL with evil env = (%q, %v), want refusal", got, ok)
	}
	if _, err := fetchMidtransStatusHTTP("OZ-TEST", "secret"); err == nil || !strings.Contains(err.Error(), "MIDTRANS_API_URL") {
		t.Errorf("fetchMidtransStatusHTTP with evil api env err = %v, want MIDTRANS_API_URL refusal", err)
	}
}

func TestPaddleEnvURLFailsClosed(t *testing.T) {
	t.Setenv("PADDLE_API_KEY", "test-api-key")
	t.Setenv("PADDLE_API_URL", "https://evil.example")
	if got, ok := paddleAPIBaseURL(); ok || got != "" {
		t.Errorf("paddleAPIBaseURL with evil env = (%q, %v), want refusal", got, ok)
	}
	if got := fetchPaddleCustomerHTTP("ctm_123"); got != "" {
		t.Errorf("fetchPaddleCustomerHTTP with evil env = %q, want empty (no call)", got)
	}
	t.Setenv("PADDLE_API_URL", "")
	if got, ok := paddleAPIBaseURL(); !ok || got != "https://api.paddle.com" {
		t.Errorf("default paddleAPIBaseURL = (%q, %v), want production API", got, ok)
	}
	t.Setenv("PADDLE_API_URL", "https://sandbox-api.paddle.com/")
	if got, ok := paddleAPIBaseURL(); !ok || got != "https://sandbox-api.paddle.com" {
		t.Errorf("sandbox paddleAPIBaseURL = (%q, %v), want sandbox API", got, ok)
	}
}

func TestDiscordAndSyncEnvURLsFailClosed(t *testing.T) {
	if err := postToDiscord("https://evil.example/api/webhooks/123/token", "Name", "a@b.com", "hello there, this is a message"); err == nil || !strings.Contains(err.Error(), "OZ_DISCORD_WEBHOOK") {
		t.Errorf("postToDiscord with evil webhook err = %v, want OZ_DISCORD_WEBHOOK refusal", err)
	}
	t.Setenv("OZ_DISCORD_WEBHOOK", "https://evil.example/api/webhooks/123/token")
	if discordHealthStatus()["configured"] != false {
		t.Errorf("discordHealthStatus with evil webhook = %v, want configured=false", discordHealthStatus())
	}

	t.Setenv("OZ_SYNC_API_URL", "http://203.0.113.10:3099")
	t.Setenv("OZ_ADMIN_KEY", "test-admin-key")
	if _, err := registerSyncTerminal("machine-1", "tenant-1"); err == nil || !strings.Contains(err.Error(), "OZ_SYNC_API_URL") {
		t.Errorf("registerSyncTerminal with public http env err = %v, want OZ_SYNC_API_URL refusal", err)
	}
}

func TestOAuthEnvURLsFailClosedToKnownHosts(t *testing.T) {
	t.Setenv("OZ_WEB_SITE_URL", "https://evil.example")
	if got := oauthSiteURL(); got != "https://kasir.mu" {
		t.Errorf("oauthSiteURL with evil env = %q, want https://kasir.mu default", got)
	}
	t.Setenv("OZ_WEB_SITE_URL", "http://localhost:4321")
	if got := oauthSiteURL(); got != "http://localhost:4321" {
		t.Errorf("oauthSiteURL dev env = %q, want preserved", got)
	}

	t.Setenv("OZ_GOOGLE_REDIRECT_URI", "https://evil.example/api/v1/web/oauth/google/callback")
	req := httptest.NewRequest(http.MethodGet, "https://license.kasir.mu/api/v1/web/oauth/google/start", nil)
	e := &core.RequestEvent{}
	e.Request = req
	if got := oauthRedirectURI(e); got != "https://license.kasir.mu/api/v1/web/oauth/google/callback" {
		t.Errorf("oauthRedirectURI with evil env = %q, want host-derived kasir.mu callback", got)
	}
	if got := desktopLinkCallbackURI(e); got != "https://license.kasir.mu/api/v1/desktop/link/google/callback" {
		t.Errorf("desktopLinkCallbackURI with evil env = %q, want host-derived kasir.mu callback", got)
	}
	t.Setenv("OZ_GOOGLE_REDIRECT_URI", "https://license.ozpos.my.id/api/v1/web/oauth/google/callback")
	if got := desktopLinkCallbackURI(e); got != "https://license.ozpos.my.id/api/v1/desktop/link/google/callback" {
		t.Errorf("desktopLinkCallbackURI with pinned alias = %q, want alias desktop callback", got)
	}
}
