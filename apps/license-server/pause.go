package main

import (
	"errors"
	"fmt"
	"log"
	"net/http"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// PauseRequest is the JSON body for POST /api/v1/license/pause.
type PauseRequest struct {
	PauseMonths int `json:"pause_months"` // 1, 2, or 3
	// TenantID is never honored: web pause derives the tenant from
	// the session. It is a known-ignored field there so a body
	// tenant id cannot redirect the pause; the API-key pause does
	// not accept it at all.
	TenantID string `json:"tenant_id,omitempty"`
}

// handlePause returns an HTTP handler that pauses a subscription.
//
// Pause subscription (C3.3):
// - Accepts pause_months: 1 | 2 | 3
// - Sets status = "paused", paused_at = now, paused_until = now + N months
// - Preserves the original tier_key and signed_payload for resume
// - The subscription remains paused until paused_until, then auto-resumes
func handlePause(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// Cap request body at 64KB to prevent OOM via oversized JSON payloads (M4 audit).
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 64*1024)

		// Authenticate via Bearer token
		apiKey, err := extractAPIKey(e.Request.Header.Get("Authorization"))
		if err != nil {
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": err.Error()})
		}

		// Parse request body
		var req PauseRequest
		if !decodeStrictJSONBody(e.Request.Body, &req, "pause_months") {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}

		// Validate pause_months
		if req.PauseMonths < 1 || req.PauseMonths > 3 {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "pause_months must be 1, 2, or 3",
			})
		}

		// ── Rate limit: shared persisted per-IP token bucket (5/hr) ──
		// pause/resume were the only findTenantByAPIKey (bcrypt) endpoints
		// without the bucket — an unauthenticated client could hammer them
		// for cheap CPU exhaustion (the exact flaw status.go's limiter
		// comment describes for /status). Applied after body validation,
		// mirroring activate.go ordering (LSE-16).
		if !ipRateLimiter.allow(e.RealIP()) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}

		// Find tenant by API key. A suspended/revoked tenant gets the
		// same refusal as resume/renew/status — pausing must not let a
		// frozen tenant freeze the paid period and bank expiry credit
		// a later resume would pay out.
		tenant, err := findTenantByAPIKey(app, apiKey)
		if err != nil || tenant.GetString("status") != "active" {
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid API key"})
		}

		// Serialize pauses per tenant: renew/resume/web-pause all hold
		// this lock, and pauseSubscription saves the whole record, so
		// fetching outside it let a concurrent renewal or web-pause
		// land between fetch and save and be overwritten by the stale
		// snapshot (renewed expiry rewound, pause window moved).
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()

		// Find the active subscription for this tenant
		sub, err := app.FindFirstRecordByFilter("subscriptions",
			"tenant_id = {:tenant_id} && status = 'active'",
			map[string]any{"tenant_id": tenant.Id})
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{
				"error": "no active subscription found",
			})
		}

		now := time.Now().UTC()
		pausedUntil, err := pauseSubscription(app, sub, req.PauseMonths, now)
		if errors.Is(err, errPauseSubscriptionExpired) {
			return e.JSON(http.StatusConflict, map[string]any{
				"error": "subscription has expired",
			})
		}
		if err != nil {
			log.Printf("pause: failed to save subscription %s: %v", sub.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to pause subscription",
			})
		}

		log.Printf("pause: subscription %s paused for %d month(s) until %s",
			sub.Id, req.PauseMonths, pausedUntil.Format(time.RFC3339))

		return e.JSON(http.StatusOK, map[string]any{
			"status":       "paused",
			"paused_at":    now.Format(time.RFC3339),
			"paused_until": pausedUntil.Format(time.RFC3339),
			"tier_key":     sub.GetString("tier_key"),
		})
	}
}

// errPauseSubscriptionExpired refuses pausing a subscription whose
// paid period already ended. Status alone cannot decide this: nothing
// flips an active subscription to expired at expires_at (the
// expired_active state admin stats surfaces), and resume credits the
// elapsed pause to expires_at — so pausing after expiry and resuming
// months later would resurrect an unpaid term, once per cycle.
var errPauseSubscriptionExpired = errors.New("subscription has expired")

// pauseSubscription is the shared pause core (API-key + web-session):
// status=paused, paused_at=now, paused_until=now+N months, tier and
// signed payload preserved for resume. A pause LONGER than the
// remaining paid period is allowed, by design: resume credits the
// ACTUAL elapsed pause to expires_at (resume.go), so the remaining
// period is frozen, not consumed, and auto-resume caps credit at the
// planned pause end. But the remaining period must still exist —
// expires_at at or before now is refused (errPauseSubscriptionExpired),
// because there is no paid time left to freeze.
func pauseSubscription(app core.App, sub *core.Record, months int, now time.Time) (pausedUntil time.Time, err error) {
	// Stale-snapshot guard, mirroring resumeSubscription: callers
	// hold the tenant lock, but writers outside it (admin revoke,
	// payment webhooks) can still move the row after the caller's
	// fetch. Re-read it and refuse unless it is still active, then
	// pause the fresh row — saving the caller's snapshot would
	// rewind a renewal that landed meanwhile, move an existing
	// pause window, or resurrect a revoked subscription to paused.
	fresh, err := app.FindRecordById("subscriptions", sub.Id)
	if err != nil {
		return time.Time{}, err
	}
	if fresh.GetString("status") != "active" {
		return time.Time{}, fmt.Errorf(
			"subscription %s is not active (status %q)", sub.Id, fresh.GetString("status"))
	}
	if !fresh.GetDateTime("expires_at").Time().After(now) {
		return time.Time{}, errPauseSubscriptionExpired
	}
	pausedUntil = now.AddDate(0, months, 0)
	fresh.Set("status", "paused")
	fresh.Set("paused_at", now)
	fresh.Set("paused_until", pausedUntil)
	if err := app.Save(fresh); err != nil {
		return time.Time{}, err
	}
	// Keep the caller record in sync with the row actually saved:
	// the API-key handler and webPauseState read status/tier/expiry
	// and the pause window off the record they passed in.
	sub.Set("status", fresh.GetString("status"))
	sub.Set("tier_key", fresh.GetString("tier_key"))
	sub.Set("expires_at", fresh.GetDateTime("expires_at").Time())
	sub.Set("grace_until", fresh.GetDateTime("grace_until").Time())
	sub.Set("paused_at", now)
	sub.Set("paused_until", pausedUntil)
	return pausedUntil, nil
}

var webPauseLimiter = &windowLimiter{
	entries: make(map[string]*windowEntry),
	limit:   5,
	window:  time.Hour,
}

// handleWebPauseSubscription implements
// POST /api/v1/web/subscription/pause — account-portal counterpart of
// the API-key pause, mirroring web resume: session-derived tenant
// (body tenant ids ignored), latest subscription, 5/hr/tenant.
// active -> paused, paused:true. already paused -> idempotent no-op
// 200 paused:false, paused_at/paused_until never moved. none/revoked/
// expired/other -> 409 no_subscription/subscription_revoked/
// subscription_expired/subscription_not_active. Non-active tenant ->
// 403, mirroring web resume. Invalid months ->
// 400 invalid_pause_months. Pause longer than remaining paid period
// is allowed (see pauseSubscription: elapsed-credit freezes it).
func handleWebPauseSubscription(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 64*1024)
		tenant, ok := resolveWebSession(app, e)
		if !ok {
			return nil
		}
		// Mirror web resume: a suspended/revoked tenant is refused
		// before the limiter, so it cannot freeze the paid period and
		// bank expiry credit a later resume would pay out.
		if tenant.GetString("status") != "active" {
			return e.JSON(http.StatusForbidden, map[string]any{
				"error": "tenant account is suspended or revoked",
			})
		}
		if !webPauseLimiter.allow(tenant.Id) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}
		var req PauseRequest
		// tenant_id stays a known-ignored field: the session names
		// the tenant and a body tenant id must never redirect the
		// pause, but any other unseen instruction refuses.
		if !decodeStrictJSONBody(e.Request.Body, &req, "pause_months", "tenant_id") || req.PauseMonths < 1 || req.PauseMonths > 3 {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid_pause_months"})
		}
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()
		subs, err := app.FindRecordsByFilter("subscriptions",
			"tenant_id = {:tenant_id}", "-starts_at", 1, 0,
			map[string]any{"tenant_id": tenant.Id})
		if err != nil {
			log.Printf("web-pause: subscription query failed for tenant %q: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "failed to pause subscription"})
		}
		if len(subs) == 0 {
			return e.JSON(http.StatusConflict, map[string]any{"error": "no_subscription"})
		}
		sub := subs[0]
		switch sub.GetString("status") {
		case "paused":
			return e.JSON(http.StatusOK, webPauseState(sub, false))
		case "active":
		case "revoked":
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription_revoked"})
		case "expired":
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription_expired"})
		default:
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription_not_active"})
		}
		now := time.Now().UTC()
		pausedUntil, err := pauseSubscription(app, sub, req.PauseMonths, now)
		if errors.Is(err, errPauseSubscriptionExpired) {
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription_expired"})
		}
		if err != nil {
			log.Printf("web-pause: failed to pause subscription %s for tenant %q: %v", sub.Id, tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "failed to pause subscription"})
		}
		log.Printf("web-pause audit: tenant=%s actor=%s subscription=%s pause_months=%d paused_until=%s",
			tenant.Id, maskEmail(tenant.GetString("email")), sub.Id, req.PauseMonths, pausedUntil.Format(time.RFC3339))
		return e.JSON(http.StatusOK, webPauseState(sub, true))
	}
}

func webPauseState(sub *core.Record, paused bool) map[string]any {
	return map[string]any{
		"status":       sub.GetString("status"),
		"tier_key":     sub.GetString("tier_key"),
		"expires_at":   formatDateField(sub, "expires_at"),
		"grace_until":  formatDateField(sub, "grace_until"),
		"paused_at":    formatDateField(sub, "paused_at"),
		"paused_until": formatDateField(sub, "paused_until"),
		"paused":       paused,
	}
}
