package main

import (
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// handleResume returns an HTTP handler that resumes a paused subscription.
//
// Resume subscription (C3.3):
//   - Finds the paused subscription for this tenant
//   - Extends expires_at (+ grace_until) by the paused duration and re-signs
//     the payload (LSE-15): pausing freezes the paid period instead of
//     consuming it, and the device's offline-verified payload stays in sync
//     with the server record
//   - Sets status = "active", clears paused_at and paused_until
//   - Returns the fresh signed_payload + signature like renew does
func handleResume(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// Cap request body at 64KB to prevent OOM via oversized JSON payloads (M4 audit).
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 64*1024)

		// ── Rate limit: shared persisted per-IP token bucket (5/hr) ──
		// pause/resume were the only findTenantByAPIKey (bcrypt) endpoints
		// without the bucket — an unauthenticated client could hammer them
		// for cheap CPU exhaustion. Applied before auth, mirroring
		// status.go ordering (LSE-16).
		if !ipRateLimiter.allow(e.RealIP()) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}

		// Authenticate via Bearer token
		apiKey, err := extractAPIKey(e.Request.Header.Get("Authorization"))
		if err != nil {
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": err.Error()})
		}

		// Find tenant by API key. A suspended/revoked tenant gets the
		// same refusal as renew/status — resuming must not resurrect a
		// subscription the operator froze.
		tenant, err := findTenantByAPIKey(app, apiKey)
		if err != nil || tenant.GetString("status") != "active" {
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid API key"})
		}

		// Serialize resumes per tenant: the web-session resume endpoint
		// and this one share resumeSubscription, and two concurrent
		// resumes of the same pause must not extend expiry twice.
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()

		// Find the paused subscription for this tenant
		sub, err := app.FindFirstRecordByFilter("subscriptions",
			"tenant_id = {:tenant_id} && status = 'paused'",
			map[string]any{"tenant_id": tenant.Id})
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{
				"error": "no paused subscription found",
			})
		}

		// ── LSE-15: extend the billing window by the paused duration ──
		// The pause is supposed to freeze the paid period, not consume it.
		// Shared with the auto-resume scanner below.
		payloadStr, signature, _, _, err := resumeSubscription(app, sub, time.Now().UTC())
		if err != nil {
			log.Printf("resume: failed to resume subscription %s: %v", sub.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to resume subscription",
			})
		}

		// Return the fresh signed payload so the device's offline-verified
		// copy updates on the same call (same contract as renew).
		return e.JSON(http.StatusOK, map[string]any{
			"status":         "active",
			"tier_key":       sub.GetString("tier_key"),
			"signed_payload": payloadStr,
			"signature":      signature,
		})
	}
}

// resumeSubscription ends a pause (LSE-15): extends expires_at + grace_until
// by the time actually spent paused, capped at the planned pause end, then
// re-signs the payload — exactly like renew does — and saves the record.
// Pausing freezes the paid period instead of consuming it, and the device's
// offline-verified payload stays in sync with the server record.
//
// Used by handleResume (early manual resume), handleWebResumeSubscription
// (web-session manual resume), and runAutoResumeScanner (paused_until
// passed with no resume call). extension is the paused duration actually
// credited to expires_at, returned for the callers' audit/response.
func resumeSubscription(app core.App, sub *core.Record, now time.Time) (payloadStr, signature string, newExpiresAt time.Time, extension time.Duration, err error) {
	// Stale-snapshot guard: the auto-resume scanner queries paused
	// subscriptions before taking the per-tenant lock, so the record
	// handed in may predate a manual resume + renewal + re-pause that
	// landed while the scanner waited for the lock. Re-read the row
	// (callers hold the tenant lock, so this read is authoritative)
	// and refuse unless it is still paused in the SAME pause window
	// the caller saw. Trusting the snapshot would cancel the new
	// pause and rewind expires_at over a paid renewal. Manual/web
	// callers fetch inside the lock, so their snapshot always matches.
	fresh, err := app.FindRecordById("subscriptions", sub.Id)
	if err != nil {
		return "", "", time.Time{}, 0, err
	}
	if fresh.GetString("status") != "paused" {
		return "", "", time.Time{}, 0, fmt.Errorf(
			"subscription %s is not paused (status %q)", sub.Id, fresh.GetString("status"))
	}
	if !pauseWindowClose(sub.GetDateTime("paused_at").Time(), fresh.GetDateTime("paused_at").Time()) ||
		!pauseWindowClose(sub.GetDateTime("paused_until").Time(), fresh.GetDateTime("paused_until").Time()) {
		return "", "", time.Time{}, 0, fmt.Errorf(
			"subscription %s pause window changed since snapshot; refusing stale resume", sub.Id)
	}
	callerSub := sub
	sub = fresh

	pausedAt := sub.GetDateTime("paused_at").Time()
	pausedUntil := sub.GetDateTime("paused_until").Time()
	oldExpiresAt := sub.GetDateTime("expires_at").Time()

	// Credit the time actually spent paused, capped at the planned pause
	// end: an early manual resume gets exactly the elapsed pause back; a
	// late/auto resume (paused_until already past) gets the PLANNED pause
	// length, not the extra time the record sat unresumed afterwards.
	extension = time.Duration(0)
	// No credit when the pause began at/after expiry (rows paused
	// before pauseSubscription refused that state): none of the
	// elapsed pause was paid time, so crediting it would resurrect
	// an unpaid term. A pause begun before expiry keeps the full
	// elapsed credit even when resume lands after expires_at.
	if !pausedAt.IsZero() && pausedAt.Before(oldExpiresAt) {
		end := now
		if !pausedUntil.IsZero() && pausedUntil.Before(now) {
			end = pausedUntil
		}
		// Cap the credit at the longest pause the pause door can
		// write (pause_months 1..3, pauseSubscription): the stored
		// window is the only other bound, so a garbled, legacy, or
		// imported row naming a year-long window -- or none at all,
		// which removed the paused_until cap entirely -- credited
		// that whole span of unpaid term and re-signed it. A
		// legitimate window ends at or before this bound by
		// construction, so no real pause loses credit.
		if maxEnd := pausedAt.AddDate(0, 3, 0); end.After(maxEnd) {
			end = maxEnd
		}
		if end.After(pausedAt) {
			extension = end.Sub(pausedAt)
		}
	}
	newExpiresAt = oldExpiresAt.Add(extension)
	newGraceUntil := calculateGraceUntil(sub.GetString("tier_key"), newExpiresAt)

	// Quota fields come from the paused subscription row itself so the
	// re-signed payload matches the DB exactly.
	var allowedTypes []string
	if err := json.Unmarshal([]byte(sub.GetString("allowed_types")), &allowedTypes); err != nil {
		allowedTypes = []string{}
	}
	resumed := SubscriptionPayload{
		TenantID:        sub.GetString("tenant_id"),
		TierKey:         sub.GetString("tier_key"),
		Status:          "active",
		MaxLocations:    sub.GetInt("max_stores"),
		MaxPOSInstances: sub.GetInt("max_pos_instances"),
		AllowedTypes:    allowedTypes,
		StartsAt:        sub.GetDateTime("starts_at").Time().Format(time.RFC3339),
		ExpiresAt:       newExpiresAt.Format(time.RFC3339),
		GraceUntil:      newGraceUntil.Format(time.RFC3339),
		IssuedAt:        now.Format(time.RFC3339),
	}
	// D2: carry any admin-authored per-feature grants into the signed payload.
	resumed.Features = featureGrantsForTenant(app, sub.GetString("tenant_id"))
	payloadStr, signature, err = signSubscription(resumed)
	if err != nil {
		return "", "", time.Time{}, 0, err
	}

	sub.Set("status", "active")
	sub.Set("paused_at", nil)
	sub.Set("paused_until", nil)
	sub.Set("expires_at", resumed.ExpiresAt)
	sub.Set("grace_until", resumed.GraceUntil)
	sub.Set("signed_payload", payloadStr)
	sub.Set("signature", signature)

	if err := app.Save(sub); err != nil {
		return "", "", time.Time{}, 0, err
	}

	// Keep the caller record in sync with the row actually saved:
	// webResumeState and the API-key handler read status/expiry off
	// the record they passed in.
	callerSub.Set("status", sub.GetString("status"))
	callerSub.Set("paused_at", nil)
	callerSub.Set("paused_until", nil)
	callerSub.Set("expires_at", resumed.ExpiresAt)
	callerSub.Set("grace_until", resumed.GraceUntil)
	callerSub.Set("signed_payload", payloadStr)
	callerSub.Set("signature", signature)

	log.Printf("resume: subscription %s resumed — expires_at extended by %s to %s",
		sub.Id, extension.Round(time.Minute), newExpiresAt.Format(time.RFC3339))
	return payloadStr, signature, newExpiresAt, extension, nil
}

// pauseWindowClose reports whether two pause timestamps name the same
// pause window. The 2s tolerance absorbs storage-precision truncation
// (PocketBase datetimes are millisecond-grade); a genuine re-pause
// moves paused_at by at least the previous pause length, because the
// scanner only snapshots windows whose paused_until already passed.
func pauseWindowClose(a, b time.Time) bool {
	if a.IsZero() || b.IsZero() {
		return a.IsZero() && b.IsZero()
	}
	d := a.Sub(b)
	if d < 0 {
		d = -d
	}
	return d <= 2*time.Second
}

// ── Auto-resume scanner (LSE-15) ─────────────────────────────────────

// startAutoResumeScanner runs a daily scan that resumes paused
// subscriptions whose paused_until has passed. Without it the auto-resume
// promise in pause.go was only honored lazily when the device called
// /resume — a paused subscription nobody resumed sat in limbo with a
// stale, never-extended billing window.
func startAutoResumeScanner(app core.App) {
	runAutoResumeScanner(app)
	ticker := time.NewTicker(24 * time.Hour)
	for range ticker.C {
		runAutoResumeScanner(app)
	}
}

func runAutoResumeScanner(app core.App) {
	subs, err := app.FindRecordsByFilter("subscriptions",
		"status = 'paused' && paused_until != '' && paused_until < {:now}",
		"-starts_at", 0, 0,
		map[string]any{"now": time.Now().UTC().Format(time.RFC3339)})
	if err != nil {
		log.Printf("auto-resume-scanner: failed to query paused subscriptions: %v", err)
		return
	}
	if len(subs) == 0 {
		return
	}

	log.Printf("auto-resume-scanner: resuming %d subscription(s) past their pause window", len(subs))
	resumed := 0
	for _, sub := range subs {
		// Same per-tenant serialization as the manual resume paths: the
		// scanner must not race a tenant's own resume of the same pause.
		unlock := tenantLocks.lock(sub.GetString("tenant_id"))
		_, _, _, _, err := resumeSubscription(app, sub, time.Now().UTC())
		unlock()
		if err != nil {
			log.Printf("auto-resume-scanner: failed to resume subscription %s: %v", sub.Id, err)
			continue
		}
		resumed++
	}
	log.Printf("auto-resume-scanner: scan complete — %d resumed", resumed)
}

// ── Web-session resume ──────────────────────────────────────────────

// webResumeLimiter bounds POST /api/v1/web/subscription/resume to 5
// calls per hour per tenant — the same budget the API-key resume gets
// per IP (ipRateLimiter), keyed by the session's tenant instead because
// the session, not the source IP, is the authenticated principal here.
// In-memory windowLimiter like the other web budgets (web_otp.go).
var webResumeLimiter = &windowLimiter{
	entries: make(map[string]*windowEntry),
	limit:   5,
	window:  time.Hour,
}

// handleWebResumeSubscription implements
// POST /api/v1/web/subscription/resume — the account-portal counterpart
// of the API-key POST /api/v1/license/resume, for a tenant whose
// subscription is paused and who wants to resume early from the website
// instead of the POS.
//
// Auth is the web session, exactly like GET /api/v1/web/me
// (resolveWebSession: Bearer session token + CORS origin allowlist).
// The tenant is derived from the session ONLY — the request body is not
// read, so a client-supplied tenant/subscription id can never redirect
// the resume at another tenant's subscription.
//
// The record acted on is the tenant's latest subscription (by
// starts_at) — the same record /me renders, so the state the portal
// shows is the state this endpoint transitions:
//
//   - paused  → resume via the shared resumeSubscription core: expiry
//     and grace extended by the ACTUAL elapsed pause (an early resume
//     never grants the planned pause months), payload re-signed,
//     status=active, pause fields cleared. 200, resumed=true.
//   - active  → idempotent no-op. 200, resumed=false, current state.
//   - none / revoked / expired / other (e.g. grace_period) → 409 with a
//     stable machine-readable error code the website localizes:
//     no_subscription / subscription_revoked / subscription_expired /
//     subscription_not_paused.
//
// The signed payload is deliberately not returned: the website has no
// use for it, and the device picks the re-signed payload up through its
// normal /status sync.
func handleWebResumeSubscription(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// Cap request body at 64KB like the other resume path, even
		// though the body is never read (tenant comes from the session).
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 64*1024)

		tenant, ok := resolveWebSession(app, e)
		if !ok {
			return nil // response already sent
		}
		if tenant.GetString("status") != "active" {
			return e.JSON(http.StatusForbidden, map[string]any{
				"error": "tenant account is suspended or revoked",
			})
		}

		if !webResumeLimiter.allow(tenant.Id) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}

		// Serialize per tenant (shared with the API-key resume and the
		// auto-resume scanner) so a double-submit cannot credit the
		// same pause twice; the second call then sees status=active
		// and no-ops.
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()

		subs, err := app.FindRecordsByFilter("subscriptions",
			"tenant_id = {:tenant_id}", "-starts_at", 1, 0,
			map[string]any{"tenant_id": tenant.Id})
		if err != nil {
			log.Printf("web-resume: subscription query failed for tenant %q: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to resume subscription",
			})
		}
		if len(subs) == 0 {
			return e.JSON(http.StatusConflict, map[string]any{"error": "no_subscription"})
		}
		sub := subs[0]

		switch sub.GetString("status") {
		case "active":
			// Idempotent no-op: already resumed (or never paused).
			return e.JSON(http.StatusOK, webResumeState(sub, false, 0))
		case "paused":
			// fall through to the shared resume core below
		case "revoked":
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription_revoked"})
		case "expired":
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription_expired"})
		default: // grace_period and any future non-paused state
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription_not_paused"})
		}

		_, _, newExpiresAt, extension, err := resumeSubscription(app, sub, time.Now().UTC())
		if err != nil {
			log.Printf("web-resume: failed to resume subscription %s for tenant %q: %v", sub.Id, tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to resume subscription",
			})
		}

		// Audit: who resumed what, and how much paused time was
		// credited to the billing window.
		log.Printf("web-resume audit: tenant=%s actor=%s subscription=%s paused_duration=%s expires_at=%s",
			tenant.Id, maskEmail(tenant.GetString("email")), sub.Id,
			extension.Round(time.Second), newExpiresAt.Format(time.RFC3339))

		return e.JSON(http.StatusOK, webResumeState(sub, true, extension))
	}
}

// webResumeState is the web resume response body: the subscription's
// current state after the call (snake_case, matching the API-key
// pause/resume responses). paused_at/paused_until are JSON null — a
// resumed or already-active subscription is by definition not paused.
func webResumeState(sub *core.Record, resumed bool, extension time.Duration) map[string]any {
	return map[string]any{
		"status":                  sub.GetString("status"),
		"tier_key":                sub.GetString("tier_key"),
		"expires_at":              formatDateField(sub, "expires_at"),
		"grace_until":             formatDateField(sub, "grace_until"),
		"paused_at":               nil,
		"paused_until":            nil,
		"resumed":                 resumed,
		"paused_duration_seconds": int64(extension / time.Second),
	}
}
