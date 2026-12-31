package main

// Validation for env-configured URLs.
//
// Several env vars name the origin a credential or PII payload is sent
// to: MIDTRANS_SNAP_URL / MIDTRANS_API_URL (server key), PADDLE_API_URL
// (API key), OZ_DISCORD_WEBHOOK (support-form name/email/message),
// OZ_SYNC_API_URL (x-admin-key), OZ_WEB_SITE_URL and
// OZ_GOOGLE_REDIRECT_URI (browser redirect targets). Read raw, a
// mistyped or hostile env value would hand those payloads to an
// arbitrary origin — the env var is configuration, but it is also the
// one input that can silently re-point every credential-bearing call
// at once, so each value is checked against the shape its service
// actually has before anything is sent:
//
//   - Vendor bases (Midtrans, Paddle): exact https host allowlist, no
//     userinfo/query/fragment, no non-default port, no path.
//   - Discord webhook: https discord.com with the webhook path shape
//     /api[/vN]/webhooks/{id}/{token} and nothing else.
//   - Sync service: a declared address with no fixed host, so https
//     to any host, or http only to a loopback/private/link-local
//     literal (the unified deployment is http://127.0.0.1:3099). A
//     public hostname over http is refused even if it might resolve
//     privately — resolution is not checked here and must not be
//     trusted to stay private.
//   - Site / Google redirect: https on the project's own hosts (the
//     alias domain included), exact callback path for the redirect.
//
// The one deliberate allowance beyond those shapes is loopback
// (localhost or a loopback IP, any port, http or https) for the
// vendor, Discord, site and redirect URLs: httptest stubs and local
// fakes are pointed at through these same env vars in tests and dev,
// and a loopback origin can only receive the payload on this machine.
// Public http is never accepted for them.
//
// Every validator returns (normalized, true) or ("", false); callers
// fail closed on false through their existing error/empty/default
// path and never fall back to sending to the raw value. The raw value
// is never logged by these helpers — a webhook URL is itself a secret
// and a rejected value may carry userinfo.

import (
	"net/netip"
	"net/url"
	"strconv"
	"strings"
)

// parseEnvURL parses raw as an absolute http(s) URL with a host and no
// userinfo, query, or fragment. Anything else is refused before the
// per-service shape checks run.
func parseEnvURL(raw string) (*url.URL, bool) {
	raw = strings.TrimSpace(raw)
	if raw == "" || strings.ContainsAny(raw, " \t\r\n\\") {
		return nil, false
	}
	u, err := url.Parse(raw)
	if err != nil || hasForbiddenURLParts(u) {
		return nil, false
	}
	if u.Scheme != "http" && u.Scheme != "https" {
		return nil, false
	}
	if u.Hostname() == "" {
		return nil, false
	}
	if !validEnvURLPort(u.Port()) {
		return nil, false
	}
	// Dot segments can route the request to a different path than the
	// one the shape checks below validated ("/pfx/../admin", a Discord
	// token of ".."); legitimate env values never need them.
	if hasDotSegment(u.Path) {
		return nil, false
	}
	// An escaped path can smuggle a different path past the shape
	// checks below than the one the server routes on; the legitimate
	// values never need escapes.
	if u.RawPath != "" {
		return nil, false
	}
	return u, true
}

// hasForbiddenURLParts reports whether u carries any part an env URL
// must not: opaque form, missing host, userinfo, query, or fragment.
func hasForbiddenURLParts(u *url.URL) bool {
	return u.Opaque != "" || u.Host == "" || u.User != nil ||
		u.RawQuery != "" || u.ForceQuery || u.Fragment != "" || u.RawFragment != ""
}

// validEnvURLPort reports whether port is empty or a canonical decimal
// port in range. A leading-zero port (":0443", ":03099") is refused
// rather than normalized, so the origin string handed to the HTTP
// client names exactly the port that was validated — no downstream
// parser gets to read it as a different number.
func validEnvURLPort(port string) bool {
	if port == "" {
		return true
	}
	if len(port) > 1 && port[0] == '0' {
		return false
	}
	n, err := strconv.Atoi(port)
	return err == nil && n >= 1 && n <= 65535
}

// hasDotSegment reports whether path contains a "." or ".." segment.
func hasDotSegment(path string) bool {
	for _, segment := range strings.Split(path, "/") {
		if segment == "." || segment == ".." {
			return true
		}
	}
	return false
}

// isLoopbackHost reports whether host is localhost or a loopback IP
// literal — the test/dev allowance. Names that merely resolve to
// loopback do not count.
func isLoopbackHost(host string) bool {
	if strings.EqualFold(host, "localhost") {
		return true
	}
	addr, err := netip.ParseAddr(host)
	return err == nil && addr.Unmap().IsLoopback()
}

// isLocalLiteralHost reports whether host is localhost or a
// loopback/private/link-local IP literal: the addresses a same-host
// or same-network service legitimately listens on without TLS.
// Shared address space (100.64.0.0/10) is deliberately excluded — it
// is provider space, not this deployment's network.
func isLocalLiteralHost(host string) bool {
	if strings.EqualFold(host, "localhost") {
		return true
	}
	addr, err := netip.ParseAddr(host)
	if err != nil {
		return false
	}
	addr = addr.Unmap()
	return addr.IsLoopback() || addr.IsPrivate() || addr.IsLinkLocalUnicast()
}

// normalizedOrigin renders scheme://host with a default https port
// dropped and the hostname lowercased, so callers can append paths
// without inheriting operator spelling quirks.
func normalizedOrigin(u *url.URL) string {
	host := strings.ToLower(u.Hostname())
	if strings.Contains(host, ":") {
		host = "[" + host + "]"
	}
	if port := u.Port(); port != "" && !(u.Scheme == "https" && port == "443") && !(u.Scheme == "http" && port == "80") {
		host += ":" + port
	}
	return u.Scheme + "://" + host
}

// validatedVendorBaseURL checks a payment-vendor API base against its
// exact https host allowlist. Loopback (any port) is the test/dev
// allowance documented at the top of this file.
func validatedVendorBaseURL(raw string, allowedHosts ...string) (string, bool) {
	u, ok := parseEnvURL(raw)
	if !ok || (u.Path != "" && u.Path != "/") {
		return "", false
	}
	if isLoopbackHost(u.Hostname()) {
		return normalizedOrigin(u), true
	}
	if u.Scheme != "https" || (u.Port() != "" && u.Port() != "443") {
		return "", false
	}
	for _, host := range allowedHosts {
		if strings.EqualFold(u.Hostname(), host) {
			return "https://" + host, true
		}
	}
	return "", false
}

// validatedDiscordWebhookURL checks the support-contact webhook: an
// https discord.com webhook URL, or loopback for test stubs.
func validatedDiscordWebhookURL(raw string) (string, bool) {
	u, ok := parseEnvURL(raw)
	if !ok {
		return "", false
	}
	if isLoopbackHost(u.Hostname()) {
		if u.Path != "" && u.Path != "/" {
			return "", false
		}
		return normalizedOrigin(u), true
	}
	if u.Scheme != "https" || !strings.EqualFold(u.Hostname(), "discord.com") ||
		(u.Port() != "" && u.Port() != "443") {
		return "", false
	}
	// /api/webhooks/{id}/{token}, optionally versioned /api/v10/...
	parts := strings.Split(strings.TrimPrefix(u.Path, "/"), "/")
	if len(parts) == 5 && parts[0] == "api" && isDiscordAPIVersion(parts[1]) {
		parts = append(parts[:1], parts[2:]...)
	}
	if len(parts) != 4 || parts[0] != "api" || parts[1] != "webhooks" ||
		!isAllDigits(parts[2]) || !isDiscordWebhookToken(parts[3]) {
		return "", false
	}
	return "https://discord.com" + u.Path, true
}

func isDiscordAPIVersion(s string) bool {
	return len(s) > 1 && s[0] == 'v' && isAllDigits(s[1:])
}

func isAllDigits(s string) bool {
	if s == "" {
		return false
	}
	for _, r := range s {
		if r < '0' || r > '9' {
			return false
		}
	}
	return true
}

func isDiscordWebhookToken(s string) bool {
	if s == "" {
		return false
	}
	for _, r := range s {
		if (r < 'a' || r > 'z') && (r < 'A' || r > 'Z') && (r < '0' || r > '9') &&
			r != '-' && r != '_' && r != '.' {
			return false
		}
	}
	return true
}

// validatedSyncBaseURL checks the declared sync-service base. The
// service has no fixed public host (split deployments name their own),
// so https to any host is accepted; http is accepted only to a
// loopback/private/link-local literal, which is how the unified
// deployment reaches it. A path prefix is preserved.
func validatedSyncBaseURL(raw string) (string, bool) {
	u, ok := parseEnvURL(raw)
	if !ok {
		return "", false
	}
	if u.Scheme == "http" && !isLocalLiteralHost(u.Hostname()) {
		return "", false
	}
	return normalizedOrigin(u) + strings.TrimSuffix(u.Path, "/"), true
}

// validatedSiteURL checks OZ_WEB_SITE_URL, the host the OAuth flow
// returns the browser to: https on the project's own domains (apex or
// subdomain, alias included), or loopback for local dev.
func validatedSiteURL(raw string) (string, bool) {
	u, ok := parseEnvURL(raw)
	if !ok || (u.Path != "" && u.Path != "/") {
		return "", false
	}
	if isLoopbackHost(u.Hostname()) {
		return normalizedOrigin(u), true
	}
	if u.Scheme != "https" || (u.Port() != "" && u.Port() != "443") {
		return "", false
	}
	host := strings.ToLower(u.Hostname())
	if host == "kasir.mu" || (strings.HasSuffix(host, ".kasir.mu") && len(host) > len(".kasir.mu")) ||
		host == "ozpos.my.id" || (strings.HasSuffix(host, ".ozpos.my.id") && len(host) > len(".ozpos.my.id")) {
		return "https://" + host, true
	}
	return "", false
}

// googleWebCallbackPath is the one path OZ_GOOGLE_REDIRECT_URI may
// name; the desktop flow derives its own callback from the same
// origin. Defined here so both flows validate against one spelling.
const googleWebCallbackPath = "/api/v1/web/oauth/google/callback"

// validatedGoogleRedirectURI checks the pinned Google callback: the
// exact callback path on a license host, or loopback for local dev
// (the docker-compose example). Anything else is ignored by callers,
// which fall back to deriving the callback from the request host —
// Google's own exact-match registration check still applies either
// way, so a refused override degrades to the unpinned flow, never to
// an attacker-chosen redirect.
func validatedGoogleRedirectURI(raw string) (string, bool) {
	u, ok := parseEnvURL(raw)
	if !ok || u.Path != googleWebCallbackPath {
		return "", false
	}
	if isLoopbackHost(u.Hostname()) {
		return normalizedOrigin(u) + googleWebCallbackPath, true
	}
	if u.Scheme != "https" || (u.Port() != "" && u.Port() != "443") {
		return "", false
	}
	host := strings.ToLower(u.Hostname())
	if host == "license.kasir.mu" || host == "license.ozpos.my.id" {
		return "https://" + host + googleWebCallbackPath, true
	}
	return "", false
}
