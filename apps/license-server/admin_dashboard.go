package main

// Admin dashboard API endpoints (ADR #42 Phase 3) — internal operations
// for the kasir.mu admin panel at admin.kasir.mu. All endpoints require
// Authorization: Bearer <OZ_ADMIN_KEY> (a server-side secret, never the
// tenant API key). They expose tenant management: list, drill-down, and
// lifecycle actions (activate/renew/revoke/tier-override).
//
// Endpoints:
//
//	GET  /api/v1/admin/tenants            — list tenants (paginated, filterable)
//	GET  /api/v1/admin/tenants/{id}       — single tenant detail + summary
//	POST /api/v1/admin/tenants/{id}/activate — activate license for tenant
//	POST /api/v1/admin/tenants/{id}/renew     — extend subscription expiry
//	POST /api/v1/admin/tenants/{id}/revoke    — revoke tenant access
//	POST /api/v1/admin/tenants/{id}/tier-override — set tier (with audit reason)
//	GET  /api/v1/admin/health             — server + DB health

import (
	"crypto/subtle"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// adminDashboardVersion is the version string reported by
// GET /api/v1/admin/health. B31: it was a stale literal ("0.0.31") — the
// health card lied about what was deployed. Keep in sync with the repo
// version lock (AGENTS.md); TestAdminHealthB31 now pins it against the
// workspace Cargo.toml rather than against a copy of itself, so a bump that
// misses this file goes red instead of silently misreporting.
// scripts/release/bump-version.mjs updates this line as part of a bump.
const adminDashboardVersion = "0.0.44"

const (
	// adminAuthFailureMax / adminAuthFailureWindow bound admin credential
	// guessing per IP: only failures consume the budget, so legitimate
	// dashboard/API traffic is never throttled, but an IP that has failed
	// this many times is refused (429) before any credential is checked.
	adminAuthFailureMax    = 10
	adminAuthFailureWindow = 15 * time.Minute
	// adminKeyMinLength is the production floor for OZ_ADMIN_KEY.
	adminKeyMinLength = 32
	// adminKeyMinDistinct rejects long-but-trivial keys ("aaaa…", "abab…")
	// while still accepting generated hex/base64 secrets.
	adminKeyMinDistinct = 12
)

var adminAuthFailureLimiter = &windowLimiter{
	entries: make(map[string]*windowEntry),
	limit:   adminAuthFailureMax,
	window:  adminAuthFailureWindow,
}

// verifyAdminKeyConfig is the boot-time admin-key gate: in production the
// key must exist and be strong, because it is a full admin credential
// with no session or MFA behind it. Outside production boot stays
// forgiving and the admin surface simply 401s without a key.
func verifyAdminKeyConfig() error {
	if !productionMode() {
		return nil
	}
	key := strings.TrimSpace(os.Getenv("OZ_ADMIN_KEY"))
	if len(key) < adminKeyMinLength {
		return fmt.Errorf("OZ_ADMIN_KEY must be at least %d characters in production (got %d); generate a random secret, e.g. openssl rand -hex 32", adminKeyMinLength, len(key))
	}
	distinct := make(map[rune]bool)
	for _, r := range key {
		distinct[r] = true
	}
	if len(distinct) < adminKeyMinDistinct {
		return fmt.Errorf("OZ_ADMIN_KEY has too little variety (%d distinct characters, need at least %d); generate a random secret, e.g. openssl rand -hex 32", len(distinct), adminKeyMinDistinct)
	}
	return nil
}

// adminKeyOK validates the Authorization: Bearer <admin_key> header.
// Reads the key from OZ_ADMIN_KEY env; a missing env or wrong key is 401.
// LSE-8: the comparison is constant-time — every other secret comparison
// in this service (api_keys, OTP codes, webhook signatures) already was.
func adminKeyOK(e *core.RequestEvent) bool {
	authHeader := e.Request.Header.Get("Authorization")
	if !strings.HasPrefix(authHeader, bearerPrefix) {
		return false
	}
	provided := strings.TrimSpace(strings.TrimPrefix(authHeader, bearerPrefix))
	expected := strings.TrimSpace(os.Getenv("OZ_ADMIN_KEY"))
	if expected == "" || provided == "" || len(provided) != len(expected) {
		return false
	}
	return subtle.ConstantTimeCompare([]byte(provided), []byte(expected)) == 1
}

// adminAuth is the middleware wrapper for admin endpoints: returns a 401
// JSON response (and false) when the caller is neither the admin key holder
// (server-to-server) nor a signed-in web session belonging to the admin
// tenant (OZ_ADMIN_EMAIL). The admin dashboard uses the browser session;
// scripts and the cloud server use the admin key.
func adminAuth(app core.App, e *core.RequestEvent) bool {
	ip := e.RealIP()
	if adminAuthFailureLimiter.exhausted(ip) {
		e.JSON(http.StatusTooManyRequests, map[string]any{
			"error": "rate limit exceeded, try again later",
		})
		return false
	}
	if adminKeyOK(e) {
		return true
	}
	// Fall back to a web session owned by the admin tenant.
	fail := func(status int, msg string) bool {
		adminAuthFailureLimiter.allow(ip)
		e.JSON(status, map[string]any{"error": msg})
		return false
	}
	token, err := extractBearerToken(e)
	if err != nil {
		return fail(http.StatusUnauthorized, "Authorization: Bearer <admin_key> header required")
	}
	tenantID := webOtpStore.getSession(hashWebToken(token))
	if tenantID == "" {
		return fail(http.StatusUnauthorized, "Authorization: Bearer <admin_key> header required")
	}
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		return fail(http.StatusUnauthorized, "Authorization: Bearer <admin_key> header required")
	}
	adminEmail := strings.TrimSpace(os.Getenv("OZ_ADMIN_EMAIL"))
	if adminEmail == "" {
		adminEmail = defaultAdminEmail
	}
	// A revoked/suspended admin tenant must not keep admin access
	// through a session minted before the revocation.
	if tenant.GetString("status") == "active" && strings.EqualFold(tenant.GetString("email"), adminEmail) {
		return true
	}
	return fail(http.StatusForbidden, "account is not an admin")
}

// refusePausedOrRevoked is the shared 409 contract for admin writes
// that must not silently unpause or resurrect a subscription. It also
// fails closed on an unrecognised status (future schema value,
// legacy/imported row, empty): falling through would force the row
// active and re-sign/extend it, granting entitlement on a status
// nobody has mapped. Mirrors the pause/resume default arms and
// mapPaddleStatus. action is the gerund for the paused message
// ("renewing", "changing tier"); refuseAction is the infinitive
// phrase for the unrecognised-status message ("renew", "change
// tier"), preserving each caller's exact refusal wording. Known
// active/expired/grace_period rows pass through: renew may extend
// all three, and tier-override applies its own expired/grace_period
// refusals after this call.
func refusePausedOrRevoked(e *core.RequestEvent, sub *core.Record, action, refuseAction string) (error, bool) {
	switch sub.GetString("status") {
	case "paused":
		return e.JSON(http.StatusConflict, map[string]any{"error": "subscription is paused; resume it before " + action}), true
	case "revoked":
		return e.JSON(http.StatusConflict, map[string]any{"error": "subscription is revoked; use grant-subscription to revive"}), true
	case "active", "expired", "grace_period":
		return nil, false
	default:
		return e.JSON(http.StatusConflict, map[string]any{"error": "subscription status is not recognised; refusing to " + refuseAction}), true
	}
}

// ── GET /api/v1/admin/tenants ─────────────────────────────────────

// handleAdminListTenants returns a paginated tenant list with summary
// counts. Supports ?page=, ?perPage=, and ?search= query params.
func handleAdminListTenants(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		page := atoiDefault(e.Request.URL.Query().Get("page"), 1)
		perPage := atoiDefault(e.Request.URL.Query().Get("perPage"), 25)
		if perPage < 1 || perPage > 100 {
			perPage = 25
		}
		if page < 1 {
			page = 1
		}
		if page > 10000 {
			page = 10000
		}

		search := strings.TrimSpace(e.Request.URL.Query().Get("search"))
		if runes := []rune(search); len(runes) > 254 {
			// Rune-wise: a byte slice could split a multi-byte rune and
			// echo invalid UTF-8 back in the response.
			search = string(runes[:254])
		}
		filter := "status != ''"
		var params map[string]any
		if search != "" {
			// Email is stored lowercased (normalizeEmail). Use a simple
			// substring regex (case-sensitive, since both sides are lowered).
			lc := strings.ToLower(search)
			filter += " && email ~ {:search}"
			params = map[string]any{"search": regexp.QuoteMeta(lc)}
		}

		// Total count (for pagination controls) — uses the established
		// FindRecordsByFilter + len pattern (no dbx.Expression needed).
		all, err := app.FindRecordsByFilter("tenants", filter, "-created", 0, 0, params)
		if err != nil {
			log.Printf("/admin/tenants: count failed: %v", err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "query failed"})
		}
		total := len(all)

		records, err := app.FindRecordsByFilter("tenants",
			filter, "-created", perPage, (page-1)*perPage, params)
		if err != nil {
			log.Printf("/admin/tenants: query failed: %v", err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "query failed"})
		}

		tenants := make([]map[string]any, 0, len(records))
		for _, rec := range records {
			tenants = append(tenants, map[string]any{
				"id":            rec.Id,
				"email":         rec.GetString("email"),
				"status":        rec.GetString("status"),
				"emailVerified": rec.GetBool("email_verified"),
				"license":       maskedLicenseSummary(app, rec.Id),
				"subscription":  subscriptionSummary(app, rec.Id),
				"health":        tenantHealth(app, rec),
				"created":       rec.GetDateTime("created").Time().Format(time.RFC3339),
			})
		}

		return e.JSON(http.StatusOK, map[string]any{
			"tenants": tenants,
			"page":    page,
			"perPage": perPage,
			"total":   total,
			"search":  search,
		})
	}
}

// ── GET /api/v1/admin/tenants/{id} ────────────────────────────────

// handleAdminGetTenant returns the full detail for one tenant including
// its license, subscription, and device list.
func handleAdminGetTenant(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenantID := e.Request.PathValue("id")
		tenant, err := app.FindRecordById("tenants", tenantID)
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}

		// Device list. A read failure is NOT an empty device list: the
		// support box would silently show "0 devices" for a tenant that may
		// have several, which is the wrong answer to give an operator
		// diagnosing why a till cannot activate. Fail closed with a 500.
		machines, err := app.FindRecordsByFilter("tenant_machines",
			"tenant_id = {:tid}", "-created", 0, 0,
			map[string]any{"tid": tenant.Id})
		if err != nil {
			log.Printf("/admin/tenants/%s (get): device list read failed: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "failed to load the tenant's devices"})
		}
		devices := make([]map[string]any, 0, len(machines))
		for _, m := range machines {
			devices = append(devices, map[string]any{
				"id":           m.Id,
				"machine_id":   m.GetString("machine_id"),
				"last_seen_at": formatDateField(m, "last_seen_at"),
				"revoked_at":   formatDateField(m, "revoked_at"),
			})
		}

		return e.JSON(http.StatusOK, map[string]any{
			"tenant": map[string]any{
				"id":            tenant.Id,
				"email":         tenant.GetString("email"),
				"phone":         tenant.GetString("phone"),
				"status":        tenant.GetString("status"),
				"emailVerified": tenant.GetBool("email_verified"),
				"created":       tenant.GetDateTime("created").Time().Format(time.RFC3339),
			},
			"license":      licenseSummary(app, tenant.Id),
			"subscription": subscriptionSummary(app, tenant.Id),
			"health":       tenantHealth(app, tenant),
			"devices":      devices,
		})
	}
}

// ── POST /api/v1/admin/tenants/{id}/activate ─────────────────────

// handleAdminActivate marks a tenant active. Requires OZ_ADMIN_KEY.
func handleAdminActivate(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		// Serialize on the per-tenant lock the tenant-facing
		// renew/pause/resume paths and admin renew/tier-override
		// hold, and fetch the tenant row only under it: this
		// handler saves the whole record, so fetching outside the
		// lock let a concurrent tenant-row write (contact edit,
		// region move, grant status flip) land between fetch and
		// save and be overwritten by the stale snapshot. Unlike
		// renew/tier-override, which fetch the tenant first but
		// only use its id, the tenant row itself is the record
		// saved here, so the lock is taken on the path id first;
		// the sharded lock allocates nothing for a nonexistent id.
		unlock := tenantLocks.lock(e.Request.PathValue("id"))
		defer unlock()

		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}
		tenant.Set("status", "active")
		if err := app.Save(tenant); err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "activate failed"})
		}
		log.Printf("/admin/tenants/%s/activate: tenant %s activated", tenant.Id, maskEmail(tenant.GetString("email")))
		return e.JSON(http.StatusOK, map[string]any{"status": "active"})
	}
}

// ── POST /api/v1/admin/tenants/{id}/renew ─────────────────────────

// renewRequest is the body for the renew endpoint.
type renewRequest struct {
	// Days to extend the subscription expiry by (default 365).
	Days int `json:"days"`
	// Optional exact expiry "YYYY-MM-DD" (inclusive — stored as the end
	// of that UTC day). Mutually exclusive with Days.
	ExpiresAt string `json:"expires_at"`
}

// handleAdminRenew extends the tenant's latest subscription expiry — by
// days (default 365) or to an exact date. Any change RE-SIGNS the
// subscription: the row and the signed payload must agree or the POS's
// offline trust checks diverge (the tenant-facing renew endpoint always
// re-signed; the admin path previously left a stale signature behind).
func handleAdminRenew(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}

		req, handled, err := parseRenewRequest(e)
		if handled {
			return err
		}

		// Serialize on the per-tenant lock the tenant-facing
		// renew/pause/resume paths hold, and fetch the subscription
		// only under it: this handler saves the whole record, so
		// fetching outside the lock let a concurrent pause or
		// renewal land between fetch and save and be overwritten
		// by the stale snapshot (pause silently undone, renewed
		// expiry rewound). Mirrors handlePause (pause.go).
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()

		// Find the latest subscription.
		subs, err := app.FindRecordsByFilter("subscriptions",
			"tenant_id = {:tid}", "-starts_at", 1, 0,
			map[string]any{"tid": tenant.Id})
		if err != nil || len(subs) == 0 {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "no subscription found"})
		}
		sub := subs[0]

		// Renew extends a live or lapsed subscription; it must not
		// silently unpause (destroying the freeze credit resume
		// pays out, with the pause window still set) or resurrect
		// a revoked subscription. Unpausing is resume; revival is
		// grant-subscription, which also flips the tenant and
		// clears device revocations.
		if handledErr, handled := refusePausedOrRevoked(e, sub, "renewing", "renew"); handled {
			return handledErr
		}

		newExpiry, handled, err := renewExpiry(e, req, sub)
		if handled {
			return err
		}
		newExpiryStr := newExpiry.Format(time.RFC3339)
		sub.Set("expires_at", newExpiryStr)
		sub.Set("status", "active")
		// Grace must move with the expiry so row and payload agree.
		grace := calculateGraceUntil(sub.GetString("tier_key"), newExpiry).Format(time.RFC3339)
		sub.Set("grace_until", grace)
		// Re-sign with the current tier/quotas and the new expiry.
		payload := SubscriptionPayload{
			TenantID:        tenant.Id,
			TierKey:         sub.GetString("tier_key"),
			Status:          "active",
			MaxLocations:    sub.GetInt("max_stores"),
			MaxPOSInstances: sub.GetInt("max_pos_instances"),
			AllowedTypes:    parseAllowedTypesJSON(sub.GetString("allowed_types")),
			StartsAt:        formatDateField(sub, "starts_at"),
			ExpiresAt:       newExpiryStr,
			GraceUntil:      grace,
			IssuedAt:        time.Now().UTC().Format(time.RFC3339),
		}
		// D2: carry any admin-authored per-feature grants into the signed payload.
		payload.Features = featureGrantsForTenant(app, tenant.Id)
		payloadStr, signature, signErr := signSubscription(payload)
		if signErr != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "renew failed"})
		}
		sub.Set("signed_payload", payloadStr)
		sub.Set("signature", signature)
		if err := app.Save(sub); err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "renew failed"})
		}

		log.Printf("/admin/tenants/%s/renew: tenant %s renewed to %s",
			tenant.Id, maskEmail(tenant.GetString("email")), newExpiryStr)
		return e.JSON(http.StatusOK, map[string]any{
			"status":     "active",
			"expires_at": newExpiryStr,
		})
	}
}

// parseRenewRequest decodes and validates the renew body. When
// handled is true the refusal response has already been written.
func parseRenewRequest(e *core.RequestEvent) (req renewRequest, handled bool, err error) {
	if e.Request.Body != nil {
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
		raw, readErr := io.ReadAll(e.Request.Body)
		if readErr != nil {
			// Oversized/unreadable body must not silently renew
			// for the 365-day default.
			return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		if trimmed := strings.TrimSpace(string(raw)); trimmed != "" {
			decoded, handled, err := decodeRenewBody(e, raw)
			if handled {
				return decoded, true, err
			}
			req = decoded
		}
	}
	if req.Days < 0 || req.Days > 3650 {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "days must be between 1 and 3650"})
	}
	if req.ExpiresAt != "" && req.Days > 0 {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "use days or expires_at, not both"})
	}
	return req, false, nil
}

// decodeRenewBody validates and decodes a non-empty renew body:
// presence is checked on the raw object (see the comment inside), so
// an instruction the struct cannot see refuses instead of granting
// the default year. When handled is true the refusal response has
// already been written.
func decodeRenewBody(e *core.RequestEvent, raw []byte) (req renewRequest, handled bool, err error) {
	// An empty body or {} is the deliberate 365-day
	// default. A body carrying an instruction the
	// struct cannot see must refuse instead of
	// decoding to the zero value and granting that
	// default year: a misspelled field name, an
	// explicit null, days:0, or an empty expires_at
	// all used to renew +365d, and duplicate keys
	// silently resolved last-wins (days 30 then 3650
	// granted ten years). Presence is checked
	// on the raw object because null and absent
	// decode identically into the struct.
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	for name, value := range fields {
		if name != "days" && name != "expires_at" {
			return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "unknown field in renew body (use days or expires_at)"})
		}
		if string(value) == "null" {
			return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must not be null"})
		}
	}
	if dup := duplicateJSONKey(raw); dup != "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "duplicate field " + dup + " in renew body",
		})
	}
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&req); err != nil {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	if _, present := fields["days"]; present && req.Days == 0 {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "days must be between 1 and 3650"})
	}
	if _, present := fields["expires_at"]; present && req.ExpiresAt == "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be YYYY-MM-DD"})
	}
	return req, false, nil
}

// renewExpiry resolves the requested new expiry: the exact
// expires_at date, or days added to max(now, current expiry). When
// handled is true the refusal response has already been written.
func renewExpiry(e *core.RequestEvent, req renewRequest, sub *core.Record) (newExpiry time.Time, handled bool, err error) {
	if req.ExpiresAt != "" {
		t, err := parseInclusiveDate(req.ExpiresAt)
		if err != nil {
			return time.Time{}, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be YYYY-MM-DD"})
		}
		if !t.After(time.Now().UTC()) {
			return time.Time{}, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be in the future"})
		}
		if t.After(time.Now().UTC().AddDate(10, 0, 0)) {
			return time.Time{}, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be within 10 years"})
		}
		newExpiry = t
	} else {
		if req.Days <= 0 {
			req.Days = 365
		}
		// B29: the old code anchored at time.Now(), so
		// renewing a subscription that still had months of paid time left
		// silently TRUNCATED it (2027-01-01 +30d became ~now+30d). Live
		// subs extend from their current expiry; expired ones renew from
		// now — max(now, expires_at) semantics.
		base := time.Now().UTC()
		if cur := sub.GetDateTime("expires_at").Time(); cur.After(base) {
			base = cur
		}
		newExpiry = base.Add(time.Duration(req.Days) * 24 * time.Hour)
	}
	return newExpiry, false, nil
}

// ── POST /api/v1/admin/tenants/{id}/revoke ────────────────────────

// handleAdminRevoke marks a tenant revoked.
func handleAdminRevoke(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		// Serialize on the per-tenant lock and fetch the tenant
		// row only under it, as in handleAdminActivate above:
		// this handler saves the whole record, so an unlocked
		// fetch let a concurrent tenant-row write be overwritten
		// by the stale snapshot. The session/exchange-code drops
		// below stay inside the lock so a concurrent reactivation
		// (which now takes the same lock) cannot interleave
		// between the revoked save and the drops and have its
		// fresh sessions/codes killed — or, read the other way,
		// slip a session in after the drops but before the
		// revocation is the settled state.
		unlock := tenantLocks.lock(e.Request.PathValue("id"))
		defer unlock()

		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}
		tenant.Set("status", "revoked")
		if err := app.Save(tenant); err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "revoke failed"})
		}
		// Revocation must kill live web sessions now, not at TTL:
		// session resolution does not re-check tenant status.
		dropped := webOtpStore.deleteSessionsForTenant(tenant.Id)
		// Pending exchange codes die too: an empty-origin Google code
		// would otherwise resurrect on reactivation inside its TTL.
		codesDropped := webExchangeStore.deleteForTenant(tenant.Id)
		log.Printf("/admin/tenants/%s/revoke: tenant %s revoked (sessions_dropped=%d exchange_codes_dropped=%d)", tenant.Id, maskEmail(tenant.GetString("email")), dropped, codesDropped)
		return e.JSON(http.StatusOK, map[string]any{"status": "revoked"})
	}
}

// ── POST /api/v1/admin/tenants/{id}/tier-override ─────────────────

// tierOverrideRequest is the body for the tier override endpoint.
type tierOverrideRequest struct {
	// New tier key (plus/pro/premium/enterprise).
	TierKey string `json:"tier_key"`
	// Reason for the override (audit trail).
	Reason string `json:"reason"`
}

// handleAdminTierOverride sets the tenant's subscription tier.
func handleAdminTierOverride(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}

		req, handled, err := parseTierOverrideRequest(e)
		if handled {
			return err
		}

		// Serialize on the per-tenant lock the tenant-facing
		// renew/pause/resume paths hold, and fetch the subscription
		// only under it: this handler saves the whole record, so
		// fetching outside the lock let a concurrent pause or
		// renewal land between fetch and save and be overwritten
		// by the stale snapshot (pause silently undone, renewed
		// expiry rewound). Mirrors handleAdminRenew above.
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()

		// Update the latest subscription's tier. A missing row or a
		// failed read is NOT a successful override.
		subs, err := app.FindRecordsByFilter("subscriptions",
			"tenant_id = {:tid}", "-starts_at", 1, 0,
			map[string]any{"tid": tenant.Id})
		if err != nil {
			log.Printf("/admin/tenants/%s/tier-override: subscription lookup failed: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "tier override failed"})
		}
		if len(subs) == 0 {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "no subscription found"})
		}
		sub := subs[0]

		// A tier change must not silently unpause (destroying the
		// freeze credit resume pays out, with the pause window
		// still set) or resurrect a revoked subscription — this
		// handler forces status="active" below. Unpausing is
		// resume; revival is grant-subscription, which also flips
		// the tenant and clears device revocations. Same 409
		// contract as handleAdminRenew.
		if handledErr, handled := refusePausedOrRevoked(e, sub, "changing tier", "change tier"); handled {
			return handledErr
		}
		if handledErr, handled := refuseTierChangeStatus(e, sub); handled {
			return handledErr
		}

		maxStores, maxPOS, allowedTypes := tierQuotas(req.TierKey, sub.GetString("bundle_id"))
		// Grace is a function of tier + expiry on every other re-sign
		// path (renew, grant, webhooks); recompute it here too, or a
		// downgrade keeps the old tier's longer grace in the record,
		// the signed payload, and /status, and an upgrade never
		// receives its published window.
		graceUntil := calculateGraceUntil(req.TierKey, sub.GetDateTime("expires_at").Time())
		sub.Set("grace_until", graceUntil.Format(time.RFC3339))
		sub.Set("tier_key", req.TierKey)
		sub.Set("status", "active")
		sub.Set("max_stores", maxStores)
		sub.Set("max_pos_instances", maxPOS)
		if b, merr := json.Marshal(allowedTypes); merr == nil {
			sub.Set("allowed_types", string(b))
		}
		// Re-sign so row and signed payload agree (renew precedent):
		// without this the POS keeps enforcing the old tier offline.
		payload := SubscriptionPayload{
			TenantID:        tenant.Id,
			TierKey:         req.TierKey,
			Status:          "active",
			MaxLocations:    maxStores,
			MaxPOSInstances: maxPOS,
			AllowedTypes:    allowedTypes,
			StartsAt:        formatDateField(sub, "starts_at"),
			ExpiresAt:       formatDateField(sub, "expires_at"),
			GraceUntil:      graceUntil.Format(time.RFC3339),
			IssuedAt:        time.Now().UTC().Format(time.RFC3339),
			Features:        featureGrantsForTenant(app, tenant.Id),
		}
		payloadStr, signature, signErr := signSubscription(payload)
		if signErr != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "tier override failed"})
		}
		sub.Set("signed_payload", payloadStr)
		sub.Set("signature", signature)
		if err := app.Save(sub); err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "tier override failed"})
		}

		log.Printf("/admin/tenants/%s/tier-override: tenant %s → %s (reason: %q)",
			tenant.Id, maskEmail(tenant.GetString("email")), req.TierKey, req.Reason)
		return e.JSON(http.StatusOK, map[string]any{"status": "ok", "tier_key": req.TierKey})
	}
}

// parseTierOverrideRequest decodes and validates the tier-override
// body, mirroring parseRenewRequest: a body carrying an instruction
// the struct cannot see refuses instead of applying the tier change
// anyway. When handled is true the refusal response has already
// been written.
func parseTierOverrideRequest(e *core.RequestEvent) (req tierOverrideRequest, handled bool, err error) {
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
	raw, readErr := io.ReadAll(e.Request.Body)
	if readErr != nil || strings.TrimSpace(string(raw)) == "" {
		// Oversized/unreadable/empty body must not silently
		// apply (or half-apply) a tier change.
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	// tier_key is required and reason is the optional audit
	// trail, so {"tier_key":"premium"} and an explicit empty
	// reason are legitimate. A body carrying an instruction
	// the struct cannot see must refuse instead of applying
	// the tier change anyway: a misspelled or null reason
	// used to drop the audit trail silently, an unknown
	// field (e.g. months) was ignored while the operator
	// believed the override constrained, a whitespace-only
	// reason recorded an audit entry that says nothing, a
	// null tier_key decoded to the empty string, and
	// duplicate keys silently resolved last-wins (tier_key
	// plus then enterprise granted enterprise, a duplicated
	// reason kept only the second audit entry). Presence
	// is checked on the raw object because null and absent
	// decode identically into the struct. Mirrors the admin
	// renew / enterprise-code field refusals.
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	if handled, err := validateTierOverrideFields(e, fields); handled {
		return req, true, err
	}
	if dup := duplicateJSONKey(raw); dup != "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "duplicate field " + dup + " in tier-override body",
		})
	}
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&req); err != nil {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	if req.Reason != "" && strings.TrimSpace(req.Reason) == "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "reason must not be blank"})
	}
	if req.TierKey == "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "tier_key is required"})
	}
	// B30: validate against the known tier set up front. An unknown
	// key used to fall through to the SelectField schema and surface
	// as a 500 "tier override failed" — an internal error for what is
	// really bad input (and MRR would price unknown keys at $0).
	if _, known := TierPriceUSD[req.TierKey]; !known {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "unknown tier_key"})
	}
	if len([]rune(req.Reason)) > 1024 {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "reason must be at most 1024 characters"})
	}
	return req, false, nil
}

// validateTierOverrideFields refuses unknown or null fields in the
// tier-override body, in sorted name order so the refusal names a
// deterministic field. When handled is true the refusal response has
// already been written.
func validateTierOverrideFields(e *core.RequestEvent, fields map[string]json.RawMessage) (handled bool, err error) {
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		switch name {
		case "tier_key", "reason":
		default:
			return true, e.JSON(http.StatusBadRequest, map[string]any{
				"error": "unknown field " + name + " in tier-override body (use tier_key or reason)",
			})
		}
		if string(fields[name]) == "null" {
			return true, e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must not be null"})
		}
	}
	return false, nil
}

// refuseTierChangeStatus refuses a tier change on a subscription
// whose status (or lapsed expiry) would make re-signing it active a
// resurrection; only a live active row may change tier. When handled
// is true the refusal response has already been written.
func refuseTierChangeStatus(e *core.RequestEvent, sub *core.Record) (error, bool) {
	switch sub.GetString("status") {
	case "expired":
		return e.JSON(http.StatusConflict, map[string]any{"error": "subscription is expired; renew or grant-subscription to revive"}), true
	case "grace_period":
		return e.JSON(http.StatusConflict, map[string]any{"error": "subscription is in grace period; renew or grant-subscription before changing tier"}), true
	case "active":
		// The only status a tier change may re-sign (subject to
		// the lapsed-date check below).
	default:
		// Fail closed on an unrecognised status (future schema
		// value, legacy/imported row, empty): falling through
		// would force it active and re-sign it at the new tier,
		// the same resurrection the named refusals above close,
		// reached by spelling. Mirrors the pause/resume default
		// arms and mapPaddleStatus.
		return e.JSON(http.StatusConflict, map[string]any{"error": "subscription status is not recognised; refusing to change tier"}), true
	}

	// Active-but-lapsed is the same resurrection with a stale
	// status string: nothing flips an active row to expired at
	// expires_at (pause.go errPauseSubscriptionExpired), so the
	// date decides. This handler re-signs status active at the
	// new tier without extending expires_at, and the client
	// grace deadline is expires_at + the NEW tier offline grace
	// (premium 30d / enterprise 60d vs pro 14d) — upgrading a
	// lapsed row would extend or revive an unpaid period at the
	// higher quotas. Renew first (it extends from now and
	// reactivates), then change tier. A missing/zero expiry
	// fails closed the same way.
	if !sub.GetDateTime("expires_at").Time().After(time.Now().UTC()) {
		return e.JSON(http.StatusConflict, map[string]any{"error": "subscription period has lapsed; renew before changing tier"}), true
	}
	return nil, false
}

// ── GET /api/v1/admin/health ──────────────────────────────────────

// handleAdminHealth returns server + DB health for the admin panel.
func handleAdminHealth(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		// Simple DB ping: count tenants (any error → unhealthy).
		dbOK := true
		if _, err := app.FindRecordsByFilter("tenants", "status != ''", "-created", 1, 0); err != nil {
			dbOK = false
		}
		return e.JSON(http.StatusOK, map[string]any{
			"status":    "ok",
			"db_ok":     dbOK,
			"time":      time.Now().UTC().Format(time.RFC3339),
			"version":   adminDashboardVersion,
			"smtp_host": os.Getenv("OZ_SMTP_HOST") != "",
		})
	}
}

// maskedLicenseSummary is licenseSummary with the bearer key masked:
// the tenant LIST must not bulk-disclose every tenant's full key to
// anyone holding an admin session; the detail view keeps the full key
// for support work on one tenant at a time.
func maskedLicenseSummary(app core.App, tenantID string) any {
	v := licenseSummary(app, tenantID)
	m, ok := v.(map[string]any)
	if !ok {
		return v
	}
	out := make(map[string]any, len(m))
	for k, val := range m {
		out[k] = val
	}
	if key, ok := out["key"].(string); ok && key != "" {
		out["key"] = maskLicenseKey(key)
	}
	return out
}

// atoiDefault parses s as an int, returning def when empty/invalid.
// The whole value must be numeric: "2x" is garbage input, not page 2,
// and an overflowing value falls back instead of wrapping.
func atoiDefault(s string, def int) int {
	n, err := strconv.Atoi(strings.TrimSpace(s))
	if err != nil {
		return def
	}
	return n
}
