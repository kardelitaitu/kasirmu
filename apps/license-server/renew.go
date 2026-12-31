package main

import (
	"encoding/json"
	"log"
	"net/http"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// RenewRequest is the JSON body for POST /api/v1/license/renew.
//
// Authentication: the api_key field is IGNORED for auth — the Bearer
// header is the sole credential channel (C1-followup hardening removed
// the legacy body api_key fallback). The field exists only for backward
// compatibility with old clients; new clients send api_key via
// Authorization: Bearer <api_key>.
type RenewRequest struct {
	TenantID string `json:"tenant_id"`
	APIKey   string `json:"api_key"` // ignored for auth — Bearer header is authoritative
	Key      string `json:"key"`     // newly purchased key to extend subscription
	// MachineID is this installation's device fingerprint (ADR #57 §2.5).
	//
	// Empty from a pre-#57 client, which is treated as "cannot decide" and
	// NEVER as a refusal: adding this field may only ever ADD a refusal, so an
	// old client keeps renewing exactly as it did before.
	MachineID string `json:"machine_id,omitempty"`
}

func handleRenew(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// Cap request body at 64KB to prevent OOM via oversized JSON payloads (M4 audit).
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 64*1024)
		var req RenewRequest
		if !decodeStrictJSONBody(e.Request.Body, &req, "tenant_id", "api_key", "key", "machine_id") {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "invalid request body",
			})
		}

		// ── Authenticate via Authorization: Bearer <api_key> ──────
		// The Bearer header is the SOLE credential channel (C1-followup
		// hardening removed the legacy body `api_key` fallback — a body
		// credential leaks into CDN / webserver access logs that capture
		// request bodies). The body field on RenewRequest is ignored for
		// authentication; the header is authoritative.
		apiKey, authErr := extractAPIKey(e.Request.Header.Get("Authorization"))
		if authErr != nil {
			e.Response.Header().Set("WWW-Authenticate", `Bearer realm="license"`)
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "api_key must be sent in the Authorization: Bearer <api_key> header (body api_key is no longer accepted)",
			})
		}
		req.APIKey = apiKey

		// ── Validate required fields ──────────────────────────────
		if req.TenantID == "" || req.Key == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "tenant_id and key are required",
			})
		}

		clientIP := e.RealIP()
		if !ipRateLimiter.allow(clientIP) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}

		if blocked, waitDuration := keyFailTracker.isBlocked(req.Key); blocked {
			waitStr := waitDuration.Round(time.Second).String()
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "too many attempts for this key, try again in " + waitStr,
			})
		}

		// ── Authenticate tenant by api_key ────────────────────────
		// The stored key is a bcrypt hash; findTenantByAPIKey resolves the
		// tenant via the indexed SHA-256 lookup and verifies with bcrypt
		// (lazily migrating legacy plaintext rows).
		tenant, err := findTenantByAPIKey(app, req.APIKey)
		if err != nil || tenant.GetString("status") != "active" {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "invalid api_key or tenant is not active",
			})
		}
		if tenant.GetString("id") != req.TenantID {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "tenant_id does not match api_key",
			})
		}

		// ── ADR #57 §2.5: refuse renewal to a DEVICE that failed its build check ──
		//
		// Placed AFTER authentication on purpose: an unauthenticated caller must
		// not be able to probe which devices are flagged by reading the status
		// code. It is also after the tenant_id check, so the refusal implies a
		// valid credential.
		//
		// The message is the SAME generic one this endpoint already returns for a
		// non-active tenant (ADR #57 §Q-D: a fingerprint refusal must be
		// indistinguishable from an ordinary lapse, or it tells the attacker
		// precisely which control fired). Returning a distinct string here would
		// undo that decision in the one place the client can read it.
		//
		// Scope: this denies PERSISTENCE, not access. The device keeps operating
		// on its current signed entitlement until it expires (§2.5), because
		// locking a till mid-shift on a false positive costs more than the abuse
		// it prevents.
		if deviceHasFingerprintMismatch(app, req.MachineID) {
			log.Printf("/renew: refused for tenant %q — device %q has a fingerprint mismatch (ADR #57 §2.5)",
				tenant.Id, req.MachineID)
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "invalid api_key or tenant is not active",
			})
		}
		// ── Per-tenant lock (Fix #3: renewal TOCTOU) ─────────────
		// Two concurrent renewals with DIFFERENT keys for the SAME
		// tenant must serialize. Without this, both read the same
		// currentSub, compute the same newExpiresAt, and save — the
		// second write wins, wasting one key purchase.
		//
		// Lock ordering: tenant → key (consistent, no deadlock).
		// Acquired AFTER authentication so unauthenticated requests
		// don't waste lock slots.
		unlockTenant := tenantLocks.lock(req.TenantID)
		defer unlockTenant()

		// ── Per-key activation lock (C2/C3 audit fix) ──────────────
		// Serialise requests for the same license key to prevent a
		// TOCTOU race: without this lock, two concurrent renewals for
		// the same key can both read keyRecord.GetString("status") ==
		// "unused" before either saves "activated", silently granting
		// the customer an extra renewed subscription for one key
		// purchase. Mirrors the same lock pattern used in activate.go
		// so activation and renewal share the per-key mutex.
		unlock := activationLocks.lock(req.Key)
		defer unlock()

		// ── Validate the NEW license key ──────────────────────────
		keyRecord, err := app.FindFirstRecordByData("license_keys", "key", req.Key)
		if err != nil || keyRecord.GetString("status") != "unused" {
			keyFailTracker.recordFailure(req.Key)
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "invalid or already used license key",
			})
		}

		// ── Trial keys never renew ──────────────────────────────
		// A trial key mints a short segmented trial at activation
		// (activate.go); letting it renew would convert a 14/30-day
		// trial into a full paid term (3 years for an enterprise
		// trial key) without a purchase.
		if keyRecord.GetBool("is_trial") {
			return e.JSON(http.StatusForbidden, map[string]any{
				"error": "trial license keys cannot be used for renewal",
			})
		}

		// ── Check key expiry ────────────────────────────────────
		// An unused key with a past expiry date is not valid for
		// renewal — the customer never used it before it expired.
		// This mirrors the same check in activate.go.
		if keyRecord.GetDateTime("expires_at").Time().Before(time.Now()) {
			return e.JSON(http.StatusGone, map[string]any{
				"error": "license key has expired",
			})
		}

		// ── Find the latest active subscription ───────────────────
		subs, err := app.FindRecordsByFilter(
			"subscriptions",
			"tenant_id = {:tenant_id} && status = 'active'",
			"-starts_at", 1, 0,
			map[string]any{"tenant_id": req.TenantID},
		)
		if err != nil || len(subs) == 0 {
			return e.JSON(http.StatusNotFound, map[string]any{
				"error": "no active subscription found to renew",
			})
		}
		currentSub := subs[0]

		// ── Parse current subscription data & extend expiry ───────
		tierKey := keyRecord.GetString("tier_key")
		currentExpiresAt := currentSub.GetDateTime("expires_at").Time()

		// If the current subscription has already expired, start from time.Now()
		// If it's still active, append the new duration to the current expiry
		baseTime := currentExpiresAt
		if baseTime.Before(time.Now().UTC()) {
			baseTime = time.Now().UTC()
		}

		// Calculate new expiry manually based on tier
		var newExpiresAt time.Time
		switch tierKey {
		case "free":
			newExpiresAt = baseTime.AddDate(100, 0, 0)
		case "plus", "pro", "premium":
			newExpiresAt = baseTime.AddDate(1, 0, 0)
		case "enterprise":
			newExpiresAt = baseTime.AddDate(3, 0, 0)
		default:
			newExpiresAt = baseTime.AddDate(1, 0, 0)
		}

		var allowedTypes []string
		if err := json.Unmarshal([]byte(keyRecord.GetString("allowed_types")), &allowedTypes); err != nil {
			allowedTypes = []string{}
		}

		sub := SubscriptionPayload{
			TenantID: req.TenantID,
			TierKey:  tierKey,
			Status:   "active",
			// M5-audit fix: quota fields come from the NEW license key
			// (keyRecord), not from the OLD subscription (currentSub).
			// Previously, churning to a different tier (Pro→Enterprise
			// or Enterprise→Pro) left the customer with their old tier's
			// limits, which silently capped upgrades and over-provisioned
			// downgrades. Quotas are now sourced from the same key the
			// customer just paid for.
			MaxLocations:    keyRecord.GetInt("max_stores"),
			MaxPOSInstances: keyRecord.GetInt("max_pos_instances"),
			AllowedTypes:    allowedTypes,
			StartsAt:        time.Now().UTC().Format(time.RFC3339),
			ExpiresAt:       newExpiresAt.Format(time.RFC3339),
			GraceUntil:      calculateGraceUntil(tierKey, newExpiresAt).Format(time.RFC3339),
			IssuedAt:        time.Now().UTC().Format(time.RFC3339),
		}

		// D2: carry any admin-authored per-feature grants into the signed payload.
		sub.Features = featureGrantsForTenant(app, req.TenantID)
		payloadStr, signature, err := signSubscription(sub)
		if err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "signing failed",
			})
		}

		// ── Save new subscription FIRST (crash-safety ordering) ───
		// The old subscription is expired only after the replacement is
		// durably saved. The previous order (expire old → save new) left
		// the tenant with ZERO active subscriptions when the new-sub save
		// failed mid-renewal; the swapped order's worst case is two active
		// subs, which activate/renew/status all resolve by -starts_at.
		subColl, err := app.FindCollectionByNameOrId("subscriptions")
		if err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "server misconfiguration: subscriptions collection not found",
			})
		}
		newSub := core.NewRecord(subColl)
		newSub.Set("tenant_id", req.TenantID)
		newSub.Set("tier_key", tierKey)
		// M5-audit fix: persist NEW-key quota fields on the subscription
		// record so the DB row matches the signed payload above.
		newSub.Set("max_stores", keyRecord.GetInt("max_stores"))
		newSub.Set("max_pos_instances", keyRecord.GetInt("max_pos_instances"))
		newSub.Set("allowed_types", keyRecord.GetString("allowed_types"))
		newSub.Set("status", "active")
		newSub.Set("starts_at", sub.StartsAt)
		newSub.Set("expires_at", sub.ExpiresAt)
		newSub.Set("grace_until", sub.GraceUntil)
		// Persist the grafted grants on the replacement row too:
		// the old row is expired below, and the next graft reads
		// the most recent live row, so payload-only grafting lost
		// the admin grant/withhold instructions one renewal later.
		if sub.Features != nil {
			newSub.Set("feature_grants", sub.Features)
		}
		newSub.Set("signed_payload", payloadStr)
		newSub.Set("signature", signature)
		// ── Persist atomically: new sub, expire old, consume key ──
		// All three writes land or none do. The expire-old and
		// consume-key saves were log-only: a failed key write still
		// returned 200 with the signed extension while the key row
		// stayed "unused", so the same purchased key could be
		// replayed for another full term. Rolling back leaves the
		// original subscription active and the key legitimately
		// unused for exactly one healthy retry.
		txErr := app.RunInTransaction(func(txApp core.App) error {
			if err := txApp.Save(newSub); err != nil {
				return err
			}
			currentSub.Set("status", "expired")
			if err := txApp.Save(currentSub); err != nil {
				return err
			}
			keyRecord.Set("status", "activated")
			keyRecord.Set("activated_at", time.Now().UTC().Format(time.RFC3339))
			keyRecord.Set("activated_by", req.TenantID)
			return txApp.Save(keyRecord)
		})
		if txErr != nil {
			log.Printf("/renew: failed to persist renewal for tenant %q (key %s): %v",
				req.TenantID, maskLicenseKey(req.Key), txErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to save subscription",
			})
		}

		// ── Clear failure tracking for this key ─────────────────
		// The renewal succeeded — any prior failed attempts against
		// this key should be cleared so a subsequent re-activation
		// isn't blocked by the brute-force cooldown from earlier
		// typos (same fix as activate.go).
		keyFailTracker.clearKey(req.Key)

		return e.JSON(http.StatusOK, map[string]any{
			"signed_payload": payloadStr,
			"signature":      signature,
		})
	}
}
