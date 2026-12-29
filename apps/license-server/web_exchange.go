package main

// One-time session exchange (security hardening F1): lets the login flow
// hand a session to the Worker WITHOUT putting the session token in a URL.
//
// Flow:
//
//	1. Login page authenticates → POST /api/v1/web/exchange-issue
//	   (Bearer <session token>) → returns a short-lived one-time code.
//	2. The page redirects to dashboard/admin with ?code=<code> — only the
//	   one-time code ever appears in a URL, never the session token.
//	3. The Worker POSTs /api/v1/web/exchange-consume with { code } and
//	   receives a fresh session token, sets the httpOnly cookie, and
//	   redirects to a clean URL.
//
// The code is single-use and expires in 30s, so even if it leaks from a
// URL (history, access logs) it cannot be replayed for another session.

import (
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

const (
	// exchangeTTL is how long a minted exchange code stays valid.
	exchangeTTL = 30 * time.Second
	// exchangeSweepInterval is how often expired codes are cleaned up.
	exchangeSweepInterval = 1 * time.Minute
	// exchangeConsumeMax is the per-IP budget for exchange-consume
	// (defense in depth — the codes are single-use 192-bit values, so the
	// limiter is a backstop against a host spraying many guesses, not the
	// primary control). Generous because the Worker proxy fans many users
	// through shared egress IPs.
	exchangeConsumeMax = 20
	// exchangeConsumeWindow is how long the per-IP budget covers.
	exchangeConsumeWindow = 15 * time.Minute
	// exchangeIssueMax is the per-tenant budget for exchange-issue. It
	// mirrors the consume budget: the legitimate flow mints one code
	// per login redirect, so 20 per window is generous retry headroom,
	// while an authenticated mint loop (each code consumes into a
	// successor session) is bounded instead of growing the code and
	// session stores without limit.
	exchangeIssueMax = 20
	// exchangeIssueWindow is how long the per-tenant mint budget covers.
	exchangeIssueWindow = 15 * time.Minute
	// exchangeMaxCodes ceilings pending exchange codes process-wide,
	// mirroring the desktop-link code ceiling (linkMaxCodes) and the
	// pairing session ceiling (pairingMaxSessions): the per-tenant
	// budget bounds one tenant, this bounds the map itself no matter
	// how many tenants mint at once.
	exchangeMaxCodes = 5000
)

// exchangeConsumeLimiter is a per-IP backstop for browser-origin
// exchange-consume calls so one host cannot spray one-time codes faster
// than they can realistically be brute-forced (they are 48-char hex,
// single-use, 30s TTL). Server-to-server callers (the Worker proxy, which
// has no browser Origin header) are exempt: they fan many users through a
// shared egress IP, so a per-IP bucket there would throttle everyone.
// Swept by windowSweepLoop alongside the other windowed limiters.
var exchangeConsumeLimiter = &windowLimiter{
	entries: make(map[string]*windowEntry),
	limit:   exchangeConsumeMax,
	window:  exchangeConsumeWindow,
}

// exchangeIssueLimiter is the per-tenant mint budget for
// exchange-issue, keyed by the tenant derived from the validated
// session (like webPauseLimiter/webResumeLimiter) so unauthenticated
// spraying cannot burn a victim tenant's budget and a shared Worker
// egress IP never throttles unrelated tenants. Swept by
// windowSweepLoop alongside the other windowed limiters; tenant
// erasure drops the tenant's entry.
var exchangeIssueLimiter = &windowLimiter{
	entries: make(map[string]*windowEntry),
	limit:   exchangeIssueMax,
	window:  exchangeIssueWindow,
}

// errExchangeStoreFull reports the pending-code ceiling; the handler
// maps it to the same retry-shortly 503 the desktop-link start uses
// at its ceiling.
var errExchangeStoreFull = errors.New("exchange code store full")

// exchangeEntry is a minted one-time code bound to a tenant.
type exchangeEntry struct {
	tenantID string
	// originTokenHash binds the code to the session that minted it
	// (sha256(token), the session-store key). Consume requires that
	// session to still be alive, so a code cannot outlive logout or
	// session expiry inside its 30s TTL. Empty only for codes minted
	// with no originating web session (Google OAuth callback, where
	// the provider round-trip is the identity proof).
	originTokenHash   string
	expiresAt         time.Time
	createdAt         time.Time // originating session's creation (absolute-cap inheritance)
	absoluteExpiresAt time.Time
}

// hashExchangeCode derives the store key for a one-time code
// (SHA-256, mirroring hashWebToken), so a memory dump of the pending
// store never exposes a usable code.
func hashExchangeCode(code string) string {
	sum := sha256.Sum256([]byte(code))
	return hex.EncodeToString(sum[:])
}

// exchangeStore holds pending one-time exchange codes (in-memory, like the
// OTP/session stores — short-lived and single-use).
type exchangeStore struct {
	mu      sync.Mutex
	entries map[string]*exchangeEntry // key: sha256(code), never the plaintext code
	max     int
}

var webExchangeStore = &exchangeStore{
	entries: make(map[string]*exchangeEntry),
	max:     exchangeMaxCodes,
}

// ceiling is the effective pending-code bound; a store built without
// one (tests) still fails closed at the production ceiling.
func (s *exchangeStore) ceiling() int {
	if s.max <= 0 {
		return exchangeMaxCodes
	}
	return s.max
}

// full reports whether the store is at its ceiling after dropping
// expired codes. The issue handler peeks before spending the
// tenant's mint budget so a full store refuses without burning it.
func (s *exchangeStore) full() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := time.Now()
	for key, entry := range s.entries {
		if now.After(entry.expiresAt) {
			delete(s.entries, key)
		}
	}
	return len(s.entries) >= s.ceiling()
}

// mint creates a one-time code for the tenant and returns it. Only
// the code's hash is stored. originTokenHash is the minting
// session's token hash, or "" when there is no originating session
// (Google OAuth callback).
func (s *exchangeStore) mint(tenantID, originTokenHash string, createdAt, absoluteExpiresAt time.Time) (string, error) {
	b := make([]byte, 24)
	if _, err := randRead(b); err != nil {
		return "", err
	}
	code := hex.EncodeToString(b)
	s.mu.Lock()
	defer s.mu.Unlock()
	// Opportunistic expiry sweep on insert (pendingStore pattern):
	// the background sweep ticks slower than the 30s TTL, so expired
	// codes must not wedge the ceiling.
	now := time.Now()
	for pending, entry := range s.entries {
		if now.After(entry.expiresAt) {
			delete(s.entries, pending)
		}
	}
	if len(s.entries) >= s.ceiling() {
		return "", errExchangeStoreFull
	}
	s.entries[hashExchangeCode(code)] = &exchangeEntry{tenantID: tenantID, originTokenHash: originTokenHash, expiresAt: now.Add(exchangeTTL), createdAt: createdAt, absoluteExpiresAt: absoluteExpiresAt}
	return code, nil
}

// peek reads a live code's entry without consuming it, returning a
// snapshot copy so callers can never mutate the stored entry. A
// refusal that must preserve the code for a retry inside its TTL (a
// suspended tenant reactivated moments later, a transient database
// or entropy failure, an origin session restored) validates through
// peek and only takes once it will honour the code; the consume that
// follows is still the single-use gate, so two racing consumers that
// both peeked cannot both spend it (pendingStore.peek precedent).
// Returns nil when the code is unknown/expired (both treated
// identically); an expired entry is left for the sweep, not deleted
// here — peek never mutates the store.
func (s *exchangeStore) peek(code string) *exchangeEntry {
	s.mu.Lock()
	defer s.mu.Unlock()
	entry, ok := s.entries[hashExchangeCode(code)]
	if !ok || time.Now().After(entry.expiresAt) {
		return nil
	}
	snapshot := *entry
	return &snapshot
}

// consume atomically reads and deletes the code: the single-use take.
// In the consume handler it runs only after every validation and the
// successor-token generation have succeeded, so no refusal burns a
// code and a race loser (entry already taken) is refused here.
// Returns the entry, or nil when the code is unknown/expired/already
// taken (all treated identically).
func (s *exchangeStore) consume(code string) *exchangeEntry {
	s.mu.Lock()
	defer s.mu.Unlock()
	key := hashExchangeCode(code)
	entry, ok := s.entries[key]
	if !ok || time.Now().After(entry.expiresAt) {
		delete(s.entries, key)
		return nil
	}
	delete(s.entries, key)
	return entry
}

// deleteForTenant removes every pending code bound to the tenant,
// returning how many were dropped. Credential events that kill the
// tenant sessions (admin revoke, email rename, password reset,
// erasure) purge codes too: consume already refuses a non-active
// tenant or a dead origin, but an empty-origin Google code would
// resurrect if the tenant were reactivated inside its TTL. Empty
// tenantID is a no-op, never a match for malformed entries.
func (s *exchangeStore) deleteForTenant(tenantID string) int {
	return s.deleteForTenantExcept(tenantID, "")
}

// deleteForTenantExcept removes every pending code for the tenant
// except codes minted by keepOriginTokenHash, returning how many
// were dropped. Password change keeps the surviving session and its
// in-flight redirect; empty-origin codes were not minted by that
// session and are removed. An empty keep hash keeps nothing: it must
// never match the empty origin of Google-minted codes.
func (s *exchangeStore) deleteForTenantExcept(tenantID, keepOriginTokenHash string) int {
	if tenantID == "" {
		return 0
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	dropped := 0
	for key, entry := range s.entries {
		if entry.tenantID != tenantID {
			continue
		}
		if keepOriginTokenHash != "" && entry.originTokenHash == keepOriginTokenHash {
			continue
		}
		delete(s.entries, key)
		dropped++
	}
	return dropped
}

// sweep removes expired codes.
func (s *exchangeStore) sweep() {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := time.Now()
	for key, entry := range s.entries {
		if now.After(entry.expiresAt) {
			delete(s.entries, key)
		}
	}
}

// exchangeSweepLoop is the background cleanup goroutine.
func exchangeSweepLoop() {
	ticker := time.NewTicker(exchangeSweepInterval)
	defer ticker.Stop()
	for range ticker.C {
		webExchangeStore.sweep()
	}
}

// ── POST /api/v1/web/exchange-issue ────────────────────────────────

// handleExchangeIssue mints a one-time code for the authenticated tenant.
// Requires the same Bearer session as /me.
func handleExchangeIssue(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !webOriginAllowed(e) {
			return e.JSON(http.StatusForbidden, map[string]any{"error": "origin not allowed"})
		}
		token, err := extractBearerToken(e)
		if err != nil {
			e.Response.Header().Set("WWW-Authenticate", `Bearer realm="web"`)
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": "missing or invalid session token"})
		}
		tokenHash := hashWebToken(token)
		tenantID, createdAt, absoluteExpiresAt, ok := webOtpStore.sessionLifetime(tokenHash)
		if !ok {
			e.Response.Header().Set("WWW-Authenticate", `Bearer realm="web"`)
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired session"})
		}
		// Tenant-active check before the ceiling, mint budget, and
		// session touch (set-password precedent): a tenant suspended
		// after login must not mint successor sessions through this
		// door, and retrying while suspended must neither burn mint
		// budget nor keep the session alive. Missing/non-active is
		// the same uniform 401 as an expired session; a genuine
		// database failure is an honest 500, never a session oracle.
		// No subscription gate here by design — entitlement is
		// enforced at the doors that spend it, not at code mint.
		tenant, err := app.FindRecordById("tenants", tenantID)
		if err != nil {
			if errors.Is(err, sql.ErrNoRows) {
				e.Response.Header().Set("WWW-Authenticate", `Bearer realm="web"`)
				return e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired session"})
			}
			log.Printf("/web/exchange-issue: tenant lookup failed for tenant %q: %v", tenantID, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not mint exchange code"})
		}
		if tenant.GetString("status") != "active" {
			e.Response.Header().Set("WWW-Authenticate", `Bearer realm="web"`)
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired session"})
		}
		// Store ceiling first, so a full store refuses without
		// spending the tenant's mint budget on retries.
		if webExchangeStore.full() {
			return e.JSON(http.StatusServiceUnavailable, map[string]any{
				"error": "too many exchange codes in progress, try again shortly",
			})
		}
		// Per-tenant mint budget, keyed by the validated session's
		// tenant: refusal is the same 429 shape as the consume
		// limiter, and already-minted codes stay consumable.
		if !exchangeIssueLimiter.allow(tenantID) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}
		// Active-use refresh, consistent with /me. After the budget
		// check, so a refused mint loop cannot keep its session alive.
		webOtpStore.touchSession(tokenHash)

		code, err := webExchangeStore.mint(tenantID, tokenHash, createdAt, absoluteExpiresAt)
		if errors.Is(err, errExchangeStoreFull) {
			return e.JSON(http.StatusServiceUnavailable, map[string]any{
				"error": "too many exchange codes in progress, try again shortly",
			})
		}
		if err != nil {
			log.Printf("/web/exchange-issue: code mint failed: %v", err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not mint exchange code"})
		}
		return e.JSON(http.StatusOK, map[string]any{
			"code":       code,
			"expires_in": int(exchangeTTL.Seconds()),
		})
	}
}

// ── POST /api/v1/web/exchange-consume ──────────────────────────────

// exchangeConsumeRequest is the body for exchange-consume.
type exchangeConsumeRequest struct {
	Code string `json:"code"`
}

// handleExchangeConsume consumes a one-time code and issues a fresh
// session for the bound tenant. Validate-before-burn: the code is
// peeked and every check (absolute deadline, tenant active, origin
// liveness) plus successor-token generation run before the atomic
// take, so no refusal burns the code — only the successful take
// spends it, which is also the single-use gate for racing consumers.
func handleExchangeConsume(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		code, handled, err := parseExchangeConsumeCode(e)
		if handled {
			return err
		}
		tenant, handled, err := validateExchangeConsumeCode(app, e, code)
		if handled {
			return err
		}
		// Pre-generate the successor token BEFORE the take: token
		// generation is the only fallible step left (entropy), and
		// its failure must answer 500 without burning the code, so
		// the retry after entropy recovers still succeeds. The
		// successor inherits the original login's absolute deadline
		// — exchange must not launder a fresh 30 days.
		token, err := generateWebToken()
		if err != nil {
			log.Printf("/web/exchange-consume: session issuance failed for tenant %q: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not start a session"})
		}
		// Atomic take: the single-use gate. A racing consumer that
		// validated the same code loses here with the uniform 401
		// and its pre-generated token is discarded, never stored.
		taken := webExchangeStore.consume(code)
		if taken == nil {
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired code"})
		}
		expiresAt := webOtpStore.createSessionContinuing(hashWebToken(token), tenant.Id, taken.createdAt, taken.absoluteExpiresAt)
		log.Printf("/web/exchange-consume: session issued for tenant %q via one-time code", tenant.Id)
		return e.JSON(http.StatusOK, webSessionResponse(app, tenant, token, expiresAt))
	}
}

// parseExchangeConsumeCode applies the origin and rate-limit gates
// and decodes the one-time code from the request body. When handled
// is true the refusal response has already been written and err is
// that write's result.
func parseExchangeConsumeCode(e *core.RequestEvent) (code string, handled bool, err error) {
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, webMaxBodyBytes)
	if !webOriginAllowed(e) {
		return "", true, e.JSON(http.StatusForbidden, map[string]any{"error": "origin not allowed"})
	}

	// Per-IP backstop for browser-origin calls only (see
	// exchangeConsumeLimiter doc — the Worker proxy is exempt so its
	// shared egress IP never becomes a single point of throttling).
	if e.Request.Header.Get("Origin") != "" {
		if !exchangeConsumeLimiter.allow(e.RealIP()) {
			return "", true, e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}
	}

	var req exchangeConsumeRequest
	if err := json.NewDecoder(e.Request.Body).Decode(&req); err != nil {
		return "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	code = strings.TrimSpace(req.Code)
	if code == "" || len(code) < 32 {
		return "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": "code is required"})
	}
	return code, false, nil
}

// validateExchangeConsumeCode peeks the code and runs every
// validate-before-burn check (absolute deadline, tenant active,
// origin liveness) without spending it, returning the bound tenant.
// When handled is true the refusal response has already been
// written and err is that write's result.
func validateExchangeConsumeCode(app core.App, e *core.RequestEvent, code string) (tenant *core.Record, handled bool, err error) {
	entry := webExchangeStore.peek(code)
	if entry == nil || !time.Now().Before(entry.absoluteExpiresAt) {
		// The originating login's absolute deadline may pass inside
		// the 30s code TTL; exchanging then would issue a stillborn
		// session (expires_at already past) and still disclose the
		// tenant/license/subscription summaries in a 200. Refuse
		// with the same uniform 401 as an unknown/expired code.
		return nil, true, e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired code"})
	}
	tenant, err = app.FindRecordById("tenants", entry.tenantID)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			// Tenant gone: same uniform 401 as an unknown/expired
			// code. The code is not burned (peek only), though a
			// deleted tenant will not return inside the TTL.
			return nil, true, e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired code"})
		}
		// A genuine database failure must not masquerade as an
		// invalid code, and must not burn it: the retry after
		// the database recovers can still honour the code.
		log.Printf("/web/exchange-consume: tenant lookup failed for tenant %q: %v", entry.tenantID, err)
		return nil, true, e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not start a session"})
	}
	if tenant.GetString("status") != "active" {
		// Non-active tenant: same uniform 401 as an unknown/expired
		// code, matching verify-otp. Without this, an account
		// suspended inside the code TTL still earns a successor
		// session here even though every other issuance door
		// (OTP, password, desktop link) refuses it. The code is
		// not burned: reactivated inside the TTL, it still
		// consumes.
		return nil, true, e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired code"})
	}
	if entry.originTokenHash != "" {
		// The code is bound to the session that minted it: if that
		// session has since been logged out, rotated away, or
		// expired inside the code TTL, the code dies with it —
		// same uniform 401 as an unknown/expired code. Sibling
		// codes from the same origin are covered by the same
		// per-consume check; while the origin stays alive they
		// remain consumable. The refusal does not burn the code
		// (peek only), so a restored origin session inside the
		// TTL can still honour it. sessionInfo is the non-extending
		// liveness check (no sliding-TTL refresh). The origin
		// session is deliberately NOT revoked here: it is the
		// marketing-host session and the successor is the admin
		// session (host-only cookies), so revoking on consume
		// would sign the user out of the marketing host. Whether
		// consume should revoke the origin is an open ruling.
		originTenantID, _, _, originAlive := webOtpStore.sessionInfo(entry.originTokenHash)
		if !originAlive || originTenantID != entry.tenantID {
			return nil, true, e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired code"})
		}
	}
	return tenant, false, nil
}
