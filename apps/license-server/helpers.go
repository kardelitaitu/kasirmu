// Package main houses the license-server helpers shared across handlers:
// credential extraction, request parsing, billing-period normalization, body
// redaction, and — added for the rate-limit keying fix — client-IP
// normalization.
//
// # Client-IP hop model (rate-limit keying)
//
// Every rate-limit lane keys on e.RealIP(). That call only trusts the
// X-Forwarded-For chain once Settings.TrustedProxy.Headers is seeded, and
// before this fix nothing seeded it, so the Caddy reverse_proxy peer
// (localhost:8080) collapsed every client to the loopback address.
//
// The production proxy stack appends exactly two entries to X-Forwarded-For
// on the path to the license server:
//
//   - the edge (istio on license.kasir.mu, or Cloudflare on
//     license.ozpos.my.id) appends the *client*,
//   - Caddy (reverse_proxy → localhost:8080) appends the *edge*.
//
// So the real client sits 2 hops from the right end of the chain. The edge
// (Cloudflare) case is special: it exposes the client directly via the
// single-valued CF-Connecting-IP header, which the "cf" mode prefers.
//
// Worker BFF traffic adds one hop in front of that stack: the Worker
// overwrites X-Forwarded-For with the edge-observed client IP, so the
// chain is either that single entry (pass-through downstream, clamped
// correctly at any hop count) or [client, worker, edge] when downstream
// hops append, which needs LICENSE_TRUSTED_HOPS=3. See DEPLOY.md
// "Worker BFF egress" and client_ip_worker_test.go.
//
// normalizeClientIP resolves the hop-correct entry and the router middleware
// in main.go collapses the whole chain to that one value, so RealIP() — and
// therefore every limiter — keys on the real client, never 127.0.0.1.
package main

import (
	"bytes"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/netip"
	"os"
	"strconv"
	"strings"
	"sync"

	"github.com/pocketbase/pocketbase/core"
)

// bearerPrefix is the RFC 6750 scheme required on the Authorization header.
// The scheme itself ("Bearer") is case-sensitive per RFC 7235 §2.1; the
// header NAME is case-insensitive and normalized by Go's http.Header.Get.
// Declared once here so activate/renew/status all share the same prefix
// check (avoids drift if a future handler forgets to use "Bearer ").
const bearerPrefix = "Bearer "

// jsonMarshal is a thin wrapper around json.Marshal for readability.
func jsonMarshal(v any) ([]byte, error) {
	return json.Marshal(v)
}

// decodeStrictJSONBody decodes one JSON object body into dst, refusing
// anything the struct cannot see exactly once: duplicate keys (Go's
// decoder resolves them last-wins, so {"pause_months":1,
// "pause_months":3} froze three months on a body whose first
// instruction said one), unknown or case-variant fields (an
// instruction the caller believes constrained the mutation, silently
// ignored), and trailing data after the object (a second instruction
// nobody reads). Presence and spelling are checked on the raw object
// because the struct decode cannot see any of those, and
// unmarshalling the whole body also refuses trailing data. Mirrors
// the admin strict-field refusals (feature_grants.go); callers keep
// their existing generic 400 vocabulary. allowed lists every field
// the endpoint legitimately accepts, including known-ignored ones
// (web pause's body tenant_id). The caller caps the body size
// (MaxBytesReader) before calling.
func decodeStrictJSONBody(body io.Reader, dst any, allowed ...string) bool {
	_, ok := decodeStrictJSONBodyFields(body, dst, allowed...)
	return ok
}

// decodeStrictJSONBodyFields is decodeStrictJSONBody plus the raw
// field map, for callers that must distinguish an absent field (a
// deliberate default) from a present null/blank one (an instruction
// that failed to serialise): both decode to the zero value, so the
// struct alone cannot tell them apart.
func decodeStrictJSONBodyFields(body io.Reader, dst any, allowed ...string) (map[string]json.RawMessage, bool) {
	raw, err := io.ReadAll(body)
	if err != nil || strings.TrimSpace(string(raw)) == "" {
		return nil, false
	}
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return nil, false
	}
	known := make(map[string]bool, len(allowed))
	for _, name := range allowed {
		known[name] = true
	}
	for name := range fields {
		if !known[name] {
			return nil, false
		}
	}
	if duplicateJSONKey(raw) != "" {
		return nil, false
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if dec.Decode(dst) != nil {
		return nil, false
	}
	return fields, true
}

// generateAPIKey returns a 32-byte hex-encoded random string used as the
// tenant's API key for renew and status endpoints.
func generateAPIKey() string {
	b := make([]byte, 32)
	if _, err := rand.Read(b); err != nil {
		// CSPRNG failure means the OS entropy source is broken.
		// A predictable fallback is worse than crashing — the system
		// is in an unsafe state and should not generate API keys.
		log.Fatalf("crypto/rand.Read failed: %v — cannot generate secure API key", err)
	}
	return "oz_" + hex.EncodeToString(b)
}

// strDefault returns s if non-empty, otherwise returns d.
func strDefault(s, d string) string {
	if s != "" {
		return s
	}
	return d
}

// extractAPIKey resolves the api_key from the Authorization: Bearer
// header (preferred) or the legacy JSON body field (backward-compat
// for C1-pre-audit wire format). Returns:
//
//   - apiKey: the resolved api_key, or "" if neither source provided one
//   - err: non-nil iff the header is missing, malformed, or empty.
//
// The legacy body `api_key` field is deliberately NOT accepted here (the
// C1-followup hardening removed the backward-compat fallback): a body
// credential leaks into CDN / webserver access logs that capture request
// bodies, and a POS client must not have two credential channels to
// disagree about. The Bearer header is the sole authenticator.
//
// The Bearer path trims surrounding whitespace so trailing spaces after
// the token (a common copy-paste quirk) don't silently invalidate auth.
func extractAPIKey(authHeader string) (apiKey string, err error) {
	if !strings.HasPrefix(authHeader, bearerPrefix) {
		return "", errors.New("missing or malformed Authorization header (expected: Bearer <api_key>)")
	}
	key := strings.TrimSpace(strings.TrimPrefix(authHeader, bearerPrefix))
	if key == "" {
		return "", errors.New("empty api_key in Authorization: Bearer header")
	}
	return key, nil
}

// normalizeBillingPeriod canonicalizes the period vocabulary to the
// canonical plan-period format (month/year): the website's checkout sends
// monthly/yearly (from BillingPeriod), while the price map uses month/year.
// This function is shared by midtransAmountForTier (checkout → price map)
// and the webhook's custom_field3 cross-check (notification → price map)
// so both code paths agree on the vocabulary mapping.
//
// The normalization is case-insensitive and trims whitespace. Values that
// don't match any known vocabulary ("month", "year", "monthly", "yearly")
// pass through unchanged so the caller's comparison decides (and a garbage
// value mismatches the map).
func normalizeBillingPeriod(p string) string {
	switch strings.ToLower(strings.TrimSpace(p)) {
	case "monthly":
		return "month"
	case "yearly":
		return "year"
	default:
		return strings.ToLower(strings.TrimSpace(p))
	}
}

// redactRequestBody returns a JSON-string copy of body with the "api_key"
// field masked as "[REDACTED]". Used by handlers that want to log the
// request payload for debugging without leaking the credential into log
// files (which are typically retained longer and shared more broadly than
// request bodies, and may be scraped by log-aggregation tools).
//
// If body is not valid JSON, or has no api_key field, the original bytes
// are returned unchanged. We deliberately fall back to the raw bytes
// rather than an error string so a malformed-body log line is still
// useful for debugging the parse failure itself.
func redactRequestBody(body []byte) string {
	var payload map[string]any
	if err := json.Unmarshal(body, &payload); err != nil {
		return string(body)
	}
	// Only redact STRING api_key values. The wire format is always a
	// string, but if a malformed request sent null/numeric/object, the
	// unmarshal target would be a non-string Go type — trying to assign
	// "[REDACTED]" to it would silently coerce at json.Marshal (or, for
	// json.RawMessage, write the literal "[REDACTED]" inside a quoted
	// string anyway, but the type assertion is the clearer contract).
	// The type assertion confines the redaction to the case we know how
	// to handle safely; non-string api_key is preserved as-is so a
	// malformed-body log line still shows the original payload.
	if val, ok := payload["api_key"]; ok {
		if str, ok := val.(string); ok && str != "" {
			payload["api_key"] = "[REDACTED]"
		}
	}
	redacted, err := json.Marshal(payload)
	if err != nil {
		return string(body)
	}
	return string(redacted)
}

// clientIPMode selects how normalizeClientIP resolves the real client IP.
// It is read from the LICENSE_CLIENTIP_MODE env var (case-insensitive).
//
//   - "off": always return remoteIP unchanged (legacy pre-fix behaviour,
//     e.g. when testing behind no proxy or in a local single-hop setup).
//   - "xff": (default) resolve the hop-correct entry from the LAST
//     X-Forwarded-For value (see the package doc for the 2-hop model).
//   - "cf": prefer the single-valued CF-Connecting-IP header when it parses
//     as an IP, else fall back to the "xff" behaviour.
//
// An unrecognized value is a configuration error, not a default: it
// resolves to clientIPModeInvalid (forwarded headers refused) and the
// boot gate verifyClientIPConfig refuses to start on it. Silently
// mapping a typo to "xff" would select a trust posture the operator
// never declared — "of" meant to disable header trust entirely, and
// "cloudflare" meant CF-Connecting-IP, not the XFF chain.
type clientIPMode string

const (
	clientIPModeInvalid clientIPMode = ""
	clientIPModeOff     clientIPMode = "off"
	clientIPModeXFF     clientIPMode = "xff"
	clientIPModeCF      clientIPMode = "cf"
)

// maxTrustedHops caps LICENSE_TRUSTED_HOPS. Production needs 2 (3 with
// the Worker BFF hop); the cap is generous headroom, not a tuning knob.
// An over-large count is dangerous, not merely wrong: normalizeClientIP
// clamps a chain shorter than hops to the OLDEST entry, so hops=20 on
// the real 2-entry chain hands the rate-limit key to whatever a client
// prepends to X-Forwarded-For.
const maxTrustedHops = 10

// parseClientIPMode parses LICENSE_CLIENTIP_MODE: unset/blank is the
// declared default "xff"; a set value must name a mode exactly
// (padding and case are forgiven, spelling is not).
func parseClientIPMode() (clientIPMode, error) {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("LICENSE_CLIENTIP_MODE"))) {
	case "", "xff":
		return clientIPModeXFF, nil
	case "off":
		return clientIPModeOff, nil
	case "cf":
		return clientIPModeCF, nil
	default:
		return clientIPModeInvalid, fmt.Errorf("LICENSE_CLIENTIP_MODE=%q is not a client-IP mode — set it to xff (default), cf, or off", os.Getenv("LICENSE_CLIENTIP_MODE"))
	}
}

// resolveClientIPMode returns the active LICENSE_CLIENTIP_MODE for the
// per-request path. An invalid value (unreachable after the boot gate,
// unless the env changed under a running process) refuses forwarded
// headers rather than guessing a mode.
func resolveClientIPMode() clientIPMode {
	mode, err := parseClientIPMode()
	if err != nil {
		return clientIPModeInvalid
	}
	return mode
}

// parseTrustedHops parses LICENSE_TRUSTED_HOPS: unset/blank is the
// declared default 2; a set value must be a plain decimal count in
// [1, maxTrustedHops]. Signs, decimals, overflow, and out-of-range
// counts are errors — each previously defaulted or clamped to a
// different chain entry than the operator configured.
func parseTrustedHops() (int, error) {
	raw := strings.TrimSpace(os.Getenv("LICENSE_TRUSTED_HOPS"))
	if raw == "" {
		return 2, nil
	}
	for _, r := range raw {
		if r < '0' || r > '9' {
			return 0, fmt.Errorf("LICENSE_TRUSTED_HOPS=%q is not a hop count — set it to a whole number between 1 and %d (2 in production, 3 with the Worker BFF hop)", os.Getenv("LICENSE_TRUSTED_HOPS"), maxTrustedHops)
		}
	}
	n, err := strconv.Atoi(raw)
	if err != nil || n < 1 || n > maxTrustedHops {
		return 0, fmt.Errorf("LICENSE_TRUSTED_HOPS=%q is out of range — set it to a whole number between 1 and %d (2 in production, 3 with the Worker BFF hop)", os.Getenv("LICENSE_TRUSTED_HOPS"), maxTrustedHops)
	}
	return n, nil
}

// resolveTrustedHops returns the number of X-Forwarded-For hops to walk
// back from the right end to reach the real client. An invalid value
// resolves to 0, which normalizeClientIP treats as "refuse forwarded
// headers" — never a silent default or clamp (see parseTrustedHops).
func resolveTrustedHops() int {
	n, err := parseTrustedHops()
	if err != nil {
		return 0
	}
	return n
}

// verifyClientIPConfig is the boot-time client-IP gate (called from
// main before serving, beside the other verify*Config gates): a
// set-but-invalid LICENSE_CLIENTIP_MODE or LICENSE_TRUSTED_HOPS fails
// boot instead of silently defaulting the rate-limit trust posture.
func verifyClientIPConfig() error {
	if _, err := parseClientIPMode(); err != nil {
		return err
	}
	if _, err := parseTrustedHops(); err != nil {
		return err
	}
	return nil
}

// normalizeClientIP resolves the real client IP that the rate limiter should
// key on, from the proxy X-Forwarded-For chain (or CF-Connecting-IP).
//
// Parameters:
//   - header: the inbound request headers (read-only: the value is returned,
//     never written — the collapsing middleware in main.go owns the write).
//   - remoteIP: the connection peer (e.Request.RemoteAddr with the port
//     stripped). Returned unchanged for any ambiguous case.
//   - hops: how many entries from the RIGHT end of the last X-Forwarded-For
//     value the client sits at (see the package doc: 2 in production).
//
// Behaviour by mode (resolveClientIPMode):
//   - clientIPModeOff: returns remoteIP unchanged.
//   - clientIPModeCF: if the single-valued CF-Connecting-IP header parses as
//     an IP, returns it; otherwise falls through to XFF behaviour.
//   - clientIPModeXFF (default): reads the LAST X-Forwarded-For header value
//     (the one the nearest trusted proxy appended), splits on ",", trims each
//     entry, keeps only entries that parse with netip.ParseAddr, and returns
//     the entry at index len(valid)-hops, CLAMPED to 0.
//
// The clamp is the whole point. A chain SHORTER than the configured hop count
// means the edge passed the client value through UNAPPENDED (the measured
// production shape: both hops forward a single-entry XFF holding the true
// client). The oldest available entry is then the client; returning remoteIP
// — the proxy's own peer address — instead is what collapsed every client
// onto one rate-limit bucket, because main.go writes the returned value back
// and e.RealIP() keys the limiter on it. A chain LONGER than or equal to hops
// keeps the exact right-end offset model, so a genuinely appending edge still
// resolves correctly.
//
// normalizeClientIP returns remoteIP ONLY when there is no usable entry at
// all: the X-Forwarded-For header is absent or empty, or no entry in the
// chain parses as an IP. hops <= 0 still returns remoteIP. Garbage and empty
// entries are skipped WITHOUT counting toward hops, so a forged prepended
// entry can never shift which real entry is returned — only a genuine proxy
// append (always at the right end) changes the resolved IP.
//
// SECURITY ASSUMPTION: the selected entry is trustworthy only because the
// edge is assumed to sanitise (overwrite) or produce the X-Forwarded-For /
// CF-Connecting-IP header. The clamp makes the oldest available entry the
// answer when the chain is short, so an edge that merely PASSES THROUGH a
// client-supplied header hands that client its own choice of rate-limit key.
// This is not spoof-resistance; it is correctness for a pass-through edge.
// Deployments behind such an edge must rely on the edge overwriting the
// header (which is what the seed's trusted-proxy config encodes).
//
// TRUSTED PEER: forwarded headers are honoured only when the connection
// peer itself is loopback, private, or link-local — the Caddy/proxy hop
// that delivered them. A request arriving directly from a public peer
// (proxy bypassed or absent) returns remoteIP unchanged in every mode:
// otherwise that peer could choose its own rate-limit key, and every
// other client's, by sending X-Forwarded-For / CF-Connecting-IP itself.
// An unparseable or empty peer is likewise untrusted.
func normalizeClientIP(header http.Header, remoteIP string, hops int) string {
	mode := resolveClientIPMode()
	if mode == clientIPModeOff || mode == clientIPModeInvalid || !isTrustedProxyPeer(remoteIP) {
		return remoteIP
	}

	if mode == clientIPModeCF {
		if cf, ok := canonicalClientIP(header.Get("CF-Connecting-IP")); ok {
			return cf
		}
		// Fall through to XFF behaviour when CF-Connecting-IP is missing/garbage.
	}

	// XFF behaviour: the LAST header occurrence is the one the nearest trusted
	// proxy appended, which is exactly what RealIP() trusts once TrustedProxy
	// is seeded. Only valid IPs count toward the hop walk.
	values := header.Values("X-Forwarded-For")
	if len(values) == 0 {
		return remoteIP
	}
	chain := strings.Split(values[len(values)-1], ",")

	valid := make([]string, 0, len(chain))
	for _, e := range chain {
		canonical, ok := canonicalClientIP(e)
		if !ok {
			continue
		}
		valid = append(valid, canonical)
	}

	// No usable entry at all → the only case that may fall back to the peer.
	if len(valid) == 0 || hops <= 0 {
		return remoteIP
	}
	// Walk hops back from the right end, clamped to the oldest entry: a
	// shorter-than-hops chain means the edge forwarded the client value
	// unappended, so the oldest entry IS the client (see the doc comment).
	idx := len(valid) - hops
	if idx < 0 {
		idx = 0
	}
	return valid[idx]
}

// canonicalClientIP parses one forwarded entry and returns the single
// spelling every limiter keys on, or ok=false for garbage/empty entries.
// The returned string IS the rate-limit bucket, so equivalent spellings
// of one address must collapse: expanded/uppercase IPv6, a bracketed
// literal, an IPv6 zone (the proxy's interface name, which a client
// could otherwise rotate for a fresh bucket), and the IPv4-mapped form
// of an IPv4 client all canonicalize to the bare address.
func canonicalClientIP(raw string) (string, bool) {
	host := strings.TrimSpace(raw)
	host = strings.TrimPrefix(host, "[")
	host = strings.TrimSuffix(host, "]")
	addr, err := netip.ParseAddr(host)
	if err != nil {
		return "", false
	}
	return addr.WithZone("").Unmap().String(), true
}

// isTrustedProxyPeer reports whether remoteIP is an address the proxy
// stack itself connects from: loopback (Caddy reverse_proxy on the same
// host), RFC1918/ULA private, or link-local. Public peers, shared
// address space (100.64.0.0/10, provider space), and unparseable values
// are not trusted to deliver forwarded headers.
func isTrustedProxyPeer(remoteIP string) bool {
	host := strings.TrimSpace(remoteIP)
	host = strings.TrimPrefix(host, "[")
	host = strings.TrimSuffix(host, "]")
	addr, err := netip.ParseAddr(host)
	if err != nil {
		return false
	}
	addr = addr.Unmap()
	return addr.IsLoopback() || addr.IsPrivate() || addr.IsLinkLocalUnicast()
}

// stripPort returns host without its optional ":port" suffix, mirroring the
// port handling RealIP()'s fallback (e.RemoteIP()) relies on. A bare host
// with no colon is returned unchanged; an IPv6 literal in brackets keeps the
// brackets.
func stripPort(remoteAddr string) string {
	if remoteAddr == "" {
		return ""
	}
	host, _, err := net.SplitHostPort(remoteAddr)
	if err != nil {
		// No port present (e.g. a bare IP or unix socket path) — use as-is.
		return remoteAddr
	}
	return host
}

// seedClientIPSettings installs the trusted-proxy configuration that makes
// e.RealIP() (and therefore every rate limiter) trust the X-Forwarded-For
// header. Before this, Settings.TrustedProxy.Headers was empty, so RealIP()
// fell back to e.RemoteIP() — which is the Caddy loopback peer — collapsing
// every client onto 127.0.0.1 and one shared budget.
//
// UseLeftmostIP is deliberately LEFT FALSE: the router middleware in main.go
// collapses X-Forwarded-For to exactly ONE value, so leftmost/rightmost is
// irrelevant and we avoid any ambiguity about which entry RealIP() picks.
//
// The seed is idempotent per boot — if the header is already trusted it is a
// no-op — and persists via app.Save (which reloads the in-memory settings,
// so RealIP() sees it immediately, even for the very next request). The
// PB_SETTINGS row defaults exist only for a screenshots-import scenario; this
// guarantees the running server is correct regardless of how pb_data was
// provisioned.
func seedClientIPSettings(app core.App) error {
	s := app.Settings()
	// Already seeded: keep the existing config (do not overwrite a deliberate
	// operator change such as extra headers or UseLeftmostIP=true).
	if len(s.TrustedProxy.Headers) == 1 && s.TrustedProxy.Headers[0] == "X-Forwarded-For" {
		return nil
	}
	s.TrustedProxy.Headers = []string{"X-Forwarded-For"}
	// Leave UseLeftmostIP at its zero value (false).
	return app.Save(s)
}

// clientIPObserveCap is the maximum number of DISTINCT resolved client IPs
// the process will log at INFO. Once this many distinct values have been seen,
// the INFO chain line stops entirely, so the observer can never grow unbounded
// or flood production logs: a hostile client cannot force more than this many
// INFO lines for the lifetime of the process, because a new distinct IP is the
// only thing that triggers one and the seen set is hard-capped here.
const clientIPObserveCap = 50

// clientIPObserver records, at bounded rate, the raw forwarded chain +
// stripped remote + resolved client IP for the first clientIPObserveCap
// DISTINCT resolved IPs seen by the process. It exists to answer one
// production question without probing a rate-limited service: do the real
// edges (Cloudflare, istio/Envoy) APPEND to X-Forwarded-For or REPLACE it?
// That single fact decides whether the client-IP fix works in production.
//
// The two logging behaviours are deliberately separate:
//
//   - LogResolveInfo fires at most once per distinct resolved IP, and stops
//     entirely after clientIPObserveCap distinct values. It is the discovery
//     line: it always carries the raw chain, remote, and resolved IP.
//   - LogResolveMatchesRemote fires once per distinct resolved IP when the
//     resolved IP equals the remote address — the exact signature of the
//     defect, since it means the header was unusable and RealIP() will key
//     the limiter on the proxy again. It carries the raw chain so the single
//     most diagnostic line we have survives.
//
// Both guards are mutex-protected; the seen set is capped at
// clientIPObserveCap so memory is bounded regardless of request volume.
type clientIPObserver struct {
	mu    sync.Mutex
	seen  map[string]struct{}
	count int
}

// newClientIPObserver returns a ready-to-use bounded observer.
func newClientIPObserver() *clientIPObserver {
	return &clientIPObserver{seen: make(map[string]struct{})}
}

// LogResolveInfo emits the raw forwarded chain + remote + resolved client IP
// at INFO, exactly once for each distinct resolved IP, until
// clientIPObserveCap distinct values have been seen. After the cap it is a
// no-op, so there is never per-request logging. It returns true when a line
// was emitted.
func (o *clientIPObserver) LogResolveInfo(rawChain, remoteIP, resolvedIP string) bool {
	o.mu.Lock()
	defer o.mu.Unlock()
	if o.count >= clientIPObserveCap {
		return false
	}
	if _, ok := o.seen[resolvedIP]; ok {
		return false
	}
	o.seen[resolvedIP] = struct{}{}
	o.count++
	log.Printf("[client-ip] raw XFF chain: %q remote: %s resolved: %s", rawChain, remoteIP, resolvedIP)
	return true
}

// LogResolveMatchesRemote emits a WARN when the resolved client IP equals the
// stripped remote address — the defect signature — exactly once per distinct
// resolved IP. It always carries the raw chain. It returns true when a line
// was emitted.
func (o *clientIPObserver) LogResolveMatchesRemote(rawChain, remoteIP, resolvedIP string) bool {
	if resolvedIP != remoteIP {
		return false
	}
	o.mu.Lock()
	defer o.mu.Unlock()
	if _, ok := o.seen[resolvedIP]; ok {
		return false
	}
	o.seen[resolvedIP] = struct{}{}
	o.count++
	log.Printf("[client-ip] WARN resolved client IP equals remote %s (header unusable, limiter keys on proxy); raw XFF chain: %q", remoteIP, rawChain)
	return true
}
