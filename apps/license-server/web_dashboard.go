package main

// User dashboard API endpoints (ADR #42 Phase 2) — read-only resources
// scoped to the authenticated tenant. All endpoints require a Bearer
// session token (same as /me). The session is resolved via extractBearerToken
// + webOtpStore.getSession, exactly like the existing web handlers.
//
// Endpoints:
//
//	GET  /api/v1/web/usage    — tenant usage stats (device/terminal count + limits)
//	GET  /api/v1/web/devices  — registered devices for the tenant
//	POST /api/v1/web/devices/{id}/revoke — revoke one device (self-service)
//
// The three endpoints above are the only ones this file serves. An earlier
// version of this comment also listed
//
//	PATCH /api/v1/web/settings — update tenant preferences (region, notifications)
//
// which was never implemented: no handler, no route registration in main.go,
// and no caller in website/. It is removed rather than built, because
// ADR #59 §2.1a decides that the tenant's region is an admin-only field —
// the tenant-facing dashboard deliberately does not offer a region control,
// so neither this endpoint nor a "region" tenant preference is planned.
// Listed here so the next reader does not rediscover the mismatch, or
// implement a feature that an ADR has since rejected.

import (
	"database/sql"
	"errors"
	"log"
	"net/http"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// ── Shared session resolver ─────────────────────────────────────────

// resolveWebSession extracts the Bearer token, resolves the tenant, and
// returns the tenant record or writes a 401 JSON response. Callers must
// check the returned bool.
func resolveWebSession(app core.App, e *core.RequestEvent) (*core.Record, bool) {
	if !webOriginAllowed(e) {
		e.JSON(http.StatusForbidden, map[string]any{"error": "origin not allowed"})
		return nil, false
	}
	token, err := extractBearerToken(e)
	if err != nil {
		e.Response.Header().Set("WWW-Authenticate", `Bearer realm="web"`)
		e.JSON(http.StatusUnauthorized, map[string]any{"error": "missing or invalid session token"})
		return nil, false
	}
	tenantID := webOtpStore.getSession(hashWebToken(token))
	if tenantID == "" {
		e.Response.Header().Set("WWW-Authenticate", `Bearer realm="web"`)
		e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired session"})
		return nil, false
	}
	// Active-use refresh (hardening F6): every authenticated dashboard
	// call extends the session TTL so an operator who keeps the dashboard
	// open stays signed in without re-authenticating. No-op for expired
	// sessions (touchSession guards on expiry).
	webOtpStore.touchSession(hashWebToken(token))
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		webOtpStore.deleteSession(hashWebToken(token))
		e.Response.Header().Set("WWW-Authenticate", `Bearer realm="web"`)
		e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid or expired session"})
		return nil, false
	}
	return tenant, true
}

// ── GET /api/v1/web/usage ──────────────────────────────────────────

// handleWebUsage returns usage stats for the authenticated tenant.
//
// DEPRECATED (review finding R5): the account portal (AccountView.tsx)
// renders all of this from GET /api/v1/web/me — the only caller of this
// endpoint was the retired static dashboard (website/public/dashboard),
// which now redirects to the account portal. Kept for backward
// compatibility, but no longer wired into any active page.
func handleWebUsage(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		tenant, ok := resolveWebSession(app, e)
		if !ok {
			return nil // response already sent
		}

		// Count tenant_machines (devices).
		machines, err := app.FindRecordsByFilter("tenant_machines",
			"tenant_id = {:tid}", "-created", 0, 0,
			map[string]any{"tid": tenant.Id})
		if err != nil {
			// A DB failure must not masquerade as a free/empty account —
			// log it and fail loudly instead of returning zeroed limits.
			log.Printf("/web/usage: device query failed for tenant %q: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not load usage stats"})
		}
		deviceCount := len(machines)

		// Count subscriptions for this tenant.
		subs, err := app.FindRecordsByFilter("subscriptions",
			"tenant_id = {:tid}", "-created", 0, 0,
			map[string]any{"tid": tenant.Id})
		if err != nil {
			log.Printf("/web/usage: subscription query failed for tenant %q: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not load usage stats"})
		}
		subCount := len(subs)

		// Pull entitlement limits from the latest subscription.
		maxLocations := int64(0)
		maxPos := int64(0)
		maxKDS := int64(0)
		tierKey := ""
		if len(subs) > 0 {
			maxLocations = int64(subs[0].GetInt("max_stores"))
			maxPos = int64(subs[0].GetInt("max_pos_instances"))
			tierKey = subs[0].GetString("tier_key")
			// KDS is a workspace type entitlement: Free/Plus = 0, Pro = 2,
			// Premium/Enterprise = unlimited (subscription-tiers.md).
			maxKDS = maxKDSForTier(tierKey)
		}

		return e.JSON(http.StatusOK, map[string]any{
			"device_count":       deviceCount,
			"subscription_count": subCount,
			// 1g wire rename; storage keeps the historical max_stores name.
			"max_locations":     maxLocations,
			"max_pos_instances": maxPos,
			"max_kds":           maxKDS,
			"tier_key":          tierKey,
		})
	}
}

// maxKDSForTier returns the KDS screen entitlement for a tier:
// Free/Plus → 0, Pro → 2, Premium/Enterprise → 999 (effectively unlimited).
func maxKDSForTier(tier string) int64 {
	switch tier {
	case "premium", "enterprise":
		return 999
	case "pro":
		return 2
	default: // free, plus
		return 0
	}
}

// ── GET /api/v1/web/devices ────────────────────────────────────────

// handleWebDevices returns the list of registered machines for the tenant.
func handleWebDevices(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		tenant, ok := resolveWebSession(app, e)
		if !ok {
			return nil
		}

		records, err := app.FindRecordsByFilter("tenant_machines",
			"tenant_id = {:tid}",
			"-created", 0, 0,
			map[string]any{"tid": tenant.Id})
		if err != nil {
			// A DB failure must not masquerade as "no devices" — log it and
			// fail loudly so the frontend can distinguish an error from an
			// empty list.
			log.Printf("/web/devices: query failed for tenant %q: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not load devices"})
		}

		devices := make([]map[string]any, 0, len(records))
		for _, rec := range records {
			devices = append(devices, map[string]any{
				"id":         rec.Id,
				"machine_id": rec.GetString("machine_id"),
				"created":    rec.GetDateTime("created").Time().Format(time.RFC3339),
				"revoked_at": formatDateField(rec, "revoked_at"),
			})
		}

		return e.JSON(http.StatusOK, map[string]any{"devices": devices})
	}
}

// ── POST /api/v1/web/devices/{id}/revoke ─────────────────────────

// handleWebRevokeDevice lets a tenant revoke their own device (self-service).
// Sets the revoked_at timestamp on the tenant_machine record. The device
// must belong to the authenticated tenant. Idempotent: already-revoked
// devices return 200 with the existing revoked_at.
func handleWebRevokeDevice(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		tenant, ok := resolveWebSession(app, e)
		if !ok {
			return nil
		}

		deviceID := e.Request.PathValue("id")
		if deviceID == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "device id is required"})
		}

		// Serialize load-check-save per tenant: without it two concurrent
		// revokes both observe "not revoked", both write, and across a
		// second boundary return different revoked_at values for one
		// device instead of one idempotent timestamp.
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()

		// Load the machine record. Only a genuine not-found is a 404: a
		// database failure must not masquerade as a missing device.
		machine, err := app.FindRecordById("tenant_machines", deviceID)
		if err != nil {
			if errors.Is(err, sql.ErrNoRows) {
				return e.JSON(http.StatusNotFound, map[string]any{"error": "device not found"})
			}
			log.Printf("/web/devices/%s/revoke: lookup failed: %v", deviceID, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "revoke failed"})
		}

		// Ownership check — only the device's tenant can revoke it.
		// Unknown and not-yours are the same 404 on purpose: a distinct
		// 403 would be an existence oracle for other tenants' device
		// ids (sibling handlers answer 404 for both).
		if machine.GetString("tenant_id") != tenant.Id {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "device not found"})
		}

		// Idempotent: if already revoked, return the existing timestamp
		// (formatDateField — GetString leaks PocketBase's internal form
		// and would differ from the first revoke answer byte for byte).
		existing := formatDateField(machine, "revoked_at")
		if existing != "" {
			return e.JSON(http.StatusOK, map[string]any{"status": "revoked", "revoked_at": existing})
		}

		now := time.Now().UTC().Format(time.RFC3339)
		machine.Set("revoked_at", now)
		if err := app.Save(machine); err != nil {
			log.Printf("/web/devices/%s/revoke: save failed: %v", deviceID, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "revoke failed"})
		}

		log.Printf("/web/devices/%s/revoke: device %q revoked by tenant %q", deviceID, machine.GetString("machine_id"), maskEmail(tenant.GetString("email")))
		return e.JSON(http.StatusOK, map[string]any{"status": "revoked", "revoked_at": now})
	}
}
