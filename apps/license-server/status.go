package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net/http"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

type statusRequest struct {
	MachineID           string `json:"machine_id,omitempty"`
	HardwareFingerprint string `json:"hardware_fingerprint,omitempty"`
	HardwareToken       string `json:"hardware_token,omitempty"`
	Revoke              bool   `json:"revoke,omitempty"`
	// ADR #57 §2.1: the APK signing-certificate fingerprint the client
	// computed. Absent on every platform that cannot produce one (desktop,
	// or an unpinnable install), which is why this is a plain string and
	// NOT required — absence is classified as `unknown`, never `mismatch`.
	BuildFingerprint string `json:"build_fingerprint,omitempty"`
}

type statusMachineState struct {
	deviceRevoked    bool
	revokePerformed  bool
	hardwareVerified bool
	hardwareToken    string
	lastSeenAt       string
}

func revokeStatusMachineIfRequested(app core.App, machine *core.Record, tenantID string, statusReq statusRequest, deviceRevoked bool) (bool, bool, error) {
	revokePerformed := false
	// If revoke action requested and not already revoked, perform it.
	if statusReq.Revoke && !deviceRevoked {
		machine.Set("revoked_at", time.Now().UTC().Format(time.RFC3339))
		if err := app.Save(machine); err != nil {
			// A failed revocation write is not a not-revoked
			// verdict: falling through would answer
			// device_revoked=false and mint a hardware token
			// for the very device the caller asked to revoke.
			// Fail the request; a retry either performs the
			// revoke or observes it already persisted.
			log.Printf("/status: revoke failed for machine %q: %v", statusReq.MachineID, err)
			return deviceRevoked, revokePerformed, errors.New("machine revoke failed")
		}
		deviceRevoked = true
		revokePerformed = true
		log.Printf("/status: machine %q revoked for tenant %q", statusReq.MachineID, tenantID)
	}
	return deviceRevoked, revokePerformed, nil
}

func verifyStatusHardwareFingerprint(machine *core.Record, statusReq statusRequest, deviceRevoked bool) (bool, bool) {
	hardwareVerified := true
	if statusReq.HardwareFingerprint != "" {
		// Canonicalize the stored side too, so a seat bound
		// padded or uppercase before this canonicalization
		// heals instead of mismatching forever.
		storedFP := strings.ToLower(strings.TrimSpace(machine.GetString("hardware_fingerprint")))
		if storedFP == "" {
			// Bind hardware fingerprint on initial report
			machine.Set("hardware_fingerprint", statusReq.HardwareFingerprint)
		} else if storedFP != statusReq.HardwareFingerprint {
			// Mismatch: cloned machine_id or spoofed hardware anchor!
			log.Printf("/status: hardware fingerprint mismatch for machine %q: stored=%q reported=%q",
				statusReq.MachineID, storedFP, statusReq.HardwareFingerprint)
			deviceRevoked = true
			hardwareVerified = false
		}
	}
	return deviceRevoked, hardwareVerified
}

func processStatusMachine(app core.App, tenantID string, statusReq statusRequest, statusBodyParsed bool) (statusMachineState, error) {
	deviceRevoked := false
	revokePerformed := false
	hardwareVerified := true
	hardwareToken := ""
	lastSeenAt := ""
	if statusBodyParsed && statusReq.MachineID != "" {
		machines, err := app.FindRecordsByFilter(
			"tenant_machines",
			"machine_id = {:machine_id} && tenant_id = {:tenant_id}",
			"", 1, 0,
			map[string]any{
				"machine_id": statusReq.MachineID,
				"tenant_id":  tenantID,
			},
		)
		if err != nil {
			// A query failure is not a revocation verdict:
			// falling through to "not registered" answered 200
			// with device_revoked=false and the active
			// subscription even for a revoked device, which
			// clients cache. Fail the request, mirroring the
			// subscription query below; only an empty result
			// means not registered.
			log.Printf("/status: machine lookup failed for tenant=%q: %v", tenantID, err)
			return statusMachineState{hardwareVerified: hardwareVerified}, errors.New("machine lookup failed")
		}
		if len(machines) > 0 {
			machine := machines[0]
			revokedAt := machine.GetDateTime("revoked_at").Time()
			deviceRevoked = !revokedAt.IsZero()

			var revokeErr error
			deviceRevoked, revokePerformed, revokeErr = revokeStatusMachineIfRequested(app, machine, tenantID, statusReq, deviceRevoked)
			if revokeErr != nil {
				return statusMachineState{deviceRevoked: deviceRevoked, hardwareVerified: hardwareVerified}, revokeErr
			}

			// ADR #58 §2.4: periodic machine attestation & hardware fingerprint verification
			nowUTC := time.Now().UTC()
			lastSeenAt = nowUTC.Format(time.RFC3339)
			machine.Set("last_seen_at", nowUTC)

			deviceRevoked, hardwareVerified = verifyStatusHardwareFingerprint(machine, statusReq, deviceRevoked)

			if err := app.Save(machine); err != nil {
				log.Printf("/status: failed to update machine record %q: %v", statusReq.MachineID, err)
			}

			if !deviceRevoked && hardwareVerified {
				hardwareToken = mintHardwareToken(tenantID, statusReq.MachineID, statusReq.HardwareFingerprint, nowUTC.Unix())
			}
		} else {
			// Machine not registered to this tenant.
			hardwareVerified = false
		}
	}

	return statusMachineState{
		deviceRevoked:    deviceRevoked,
		revokePerformed:  revokePerformed,
		hardwareVerified: hardwareVerified,
		hardwareToken:    hardwareToken,
		lastSeenAt:       lastSeenAt,
	}, nil
}

func statusWithoutActiveSubscription(app core.App, e *core.RequestEvent, tenantID string, subsErr error, state statusMachineState) error {
	err := subsErr
	// No ACTIVE subscription: report the latest subscription's
	// own status (paused/grace_period/expired/revoked), never
	// the TENANT status. The tenant passed auth above, so its
	// status is always "active" here — reporting it conflated
	// the two axes and told clients a paused/expired
	// subscription was active, which they cached verbatim.
	// No subscription row at all is a Free tenant: active/free,
	// never "expired" (which would lock the register).
	latestStatus := "active"
	latestTier := "free"
	var latestExpires, latestGrace string
	if err == nil {
		latest, lerr := app.FindRecordsByFilter(
			"subscriptions",
			"tenant_id = {:tenant_id}",
			"-starts_at", 1, 0,
			map[string]any{"tenant_id": tenantID},
		)
		if lerr != nil {
			// Same fail-closed rule as the active query: a
			// failed latest-subscription lookup must not fall
			// through to the no-subscription defaults, which
			// would report a paused/expired/revoked tenant as
			// active/free for clients to cache. Only an empty
			// result means Free tenant.
			log.Printf("/status: latest subscription query failed for tenant=%q: %v", tenantID, lerr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "subscription lookup failed",
			})
		}
		if len(latest) > 0 {
			latestStatus = latest[0].GetString("status")
			if tier := latest[0].GetString("tier_key"); tier != "" {
				latestTier = tier
			}
			latestExpires = latest[0].GetString("expires_at")
			latestGrace = latest[0].GetString("grace_until")
		}
	}
	if err != nil {
		// A query failure is not a lifecycle verdict; answering
		// 200 with an invented status would let clients cache
		// it. Fail the request instead.
		log.Printf("/status: subscription query failed for tenant=%q: %v", tenantID, err)
		return e.JSON(http.StatusInternalServerError, map[string]any{
			"error": "subscription lookup failed",
		})
	}
	log.Printf("/status: tenant=%q has no active subscription (latest status %q)", tenantID, latestStatus)
	return e.JSON(http.StatusOK, map[string]any{
		"tenant_id": tenantID,
		"status":    latestStatus,
		// The tier is the latest subscription's (free when none
		// exists, the floor a client can always render);
		// `active: false` tells the caller nothing paid is live,
		// and the status above carries the lifecycle verdict the
		// client caches.
		"tier":              latestTier,
		"active":            false,
		"expires_at":        latestExpires,
		"grace_until":       latestGrace,
		"device_revoked":    state.deviceRevoked,
		"revoke_performed":  state.revokePerformed,
		"hardware_verified": state.hardwareVerified,
		"hardware_token":    state.hardwareToken,
		"last_seen_at":      state.lastSeenAt,
	})
}

func authenticateStatusRequest(app core.App, e *core.RequestEvent) (*core.Record, error, bool) {
	// ── Rate limit: 240 requests per IP per hour (own bucket) ──
	// /status is still throttled (it used to be unthrottled, letting an
	// attacker hammer the bcrypt verification in findTenantByAPIKey), but
	// it now draws on its OWN per-IP budget instead of the 5/hr credential
	// bucket: an authenticated, UI-driven poll must not drain the
	// brute-force budget of the unauthenticated lanes — the shipped
	// Settings screen polls /status every 30s, so sharing the bucket let
	// one open screen 429 every licence operation for the rest of the
	// hour. Applied BEFORE auth (like /activate and /renew) so failed
	// attempts cannot bypass the limiter.
	clientIP := e.RealIP()
	if !statusLimiter.allow(clientIP) {
		return nil, e.JSON(http.StatusTooManyRequests, map[string]any{
			"error": "rate limit exceeded, try again later",
		}), true
	}

	// ── Authenticate via Authorization: Bearer header ────────
	auth := e.Request.Header.Get("Authorization")
	if !strings.HasPrefix(auth, bearerPrefix) {
		log.Printf("/status: missing or malformed Authorization header")
		e.Response.Header().Set("WWW-Authenticate", `Bearer realm="license"`)
		return nil, e.JSON(http.StatusUnauthorized, map[string]any{
			"error": "api_key must be sent in the Authorization: Bearer <api_key> header (body api_key is no longer accepted)",
		}), true
	}
	apiKey := strings.TrimSpace(strings.TrimPrefix(auth, bearerPrefix))
	if apiKey == "" {
		log.Printf("/status: empty api_key after Bearer prefix")
		e.Response.Header().Set("WWW-Authenticate", `Bearer realm="license"`)
		return nil, e.JSON(http.StatusUnauthorized, map[string]any{
			"error": "api_key must be sent in the Authorization: Bearer <api_key> header (body api_key is no longer accepted)",
		}), true
	}

	// ── Look up tenant by api_key (uniquely indexed) ─────────
	// The stored key is a bcrypt hash; findTenantByAPIKey resolves the
	// tenant via the indexed SHA-256 lookup and verifies with bcrypt
	// (lazily migrating legacy plaintext rows).
	tenant, err := findTenantByAPIKey(app, apiKey)
	if err != nil || tenant.GetString("status") != "active" {
		if err != nil {
			log.Printf("/status: unknown api_key (tenant lookup failed): %v", err)
		} else {
			log.Printf("/status: tenant %q status is %q, not active",
				tenant.Id, tenant.GetString("status"))
		}
		return nil, e.JSON(http.StatusUnauthorized, map[string]any{
			"error": "invalid api_key or tenant is not active",
		}), true
	}
	return tenant, nil, false
}

// handleStatus returns the current license status for a tenant.
//
// POST /api/v1/license/status
// Authorization: Bearer <api_key>
//
// The api_key is the sole authenticator. The `tenants.api_key` column is
// uniquely indexed (see renew.go for the same lookup pattern), so we resolve
// the tenant in one query without needing a tenant_id path parameter.
// This avoids leaking the credential through webserver access logs,
// CDN request logs, browser history, or Referer headers.
//
// All authentication failures (missing/malformed header, unknown api_key,
// non-active tenant) return 401 with a generic message — never 403, which
// would imply successful authentication — and never reveal whether the
// failure was an unknown key vs. a suspended tenant.
func handleStatus(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// Cap request body at 64KB to prevent OOM via oversized JSON payloads (M4 audit).
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 64*1024)

		tenant, handledErr, handled := authenticateStatusRequest(app, e)
		if handled {
			return handledErr
		}
		tenantID := tenant.Id

		// P8-2: Machine-level revocation — checked and performed via the
		// status endpoint. Extract machine_id and revoke flag from the
		// request body BEFORE the subscription query so these fields are
		// available in ALL response paths (including fallback when no
		// active subscription exists).
		var statusReq statusRequest
		// The body is optional — empty/whitespace is a plain status
		// poll — but a body that IS sent carries side-effecting
		// intent (revoke, fingerprint binding). A malformed,
		// wrong-typed, oversized, or trailing-data body must be
		// refused, not silently dropped while answering 200 with
		// device_revoked=false / hardware_verified=true: that false
		// assurance tells the caller a revocation or attestation was
		// processed when the server never read it. Refusal happens
		// before any side effect below. Unknown fields stay
		// tolerated for forward compatibility.
		var statusBodyParsed bool
		rawBody, readErr := io.ReadAll(e.Request.Body)
		if readErr != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "invalid JSON body",
			})
		}
		if strings.TrimSpace(string(rawBody)) != "" {
			// Duplicate keys are two instructions ({"revoke":false,
			// "revoke":true} resolved last-wins and revoked); refuse
			// before any side effect. Unknown fields stay tolerated
			// above for forward compatibility — a duplicate is never
			// a forward-compatible shape.
			if duplicateJSONKey(rawBody) != "" {
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "invalid JSON body",
				})
			}
			dec := json.NewDecoder(bytes.NewReader(rawBody))
			if err := dec.Decode(&statusReq); err != nil {
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "invalid JSON body",
				})
			}
			// Exactly one JSON value: trailing data after the
			// status object is not a status report.
			var trailing any
			if err := dec.Decode(&trailing); !errors.Is(err, io.EOF) {
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "invalid JSON body",
				})
			}
			statusBodyParsed = true
			// Canonicalize the machine identity the same way activate
			// does (canonicalMachineID: trim + lowercase): the seat is
			// stored under that spelling, so a padded or uppercase
			// machine_id must name that seat. Uncanonicalized it missed
			// the lookup below, answering device_revoked=false for a
			// revoked device and silently performing no revocation for
			// revoke:true. Case/trim folding only -- a garbled id still
			// misses the lookup and answers hardware_verified=false,
			// never the empty-id verified default.
			statusReq.MachineID = strings.ToLower(strings.TrimSpace(statusReq.MachineID))
			// Same canonicalization for the hardware fingerprint
			// (normalizeHardwareFingerprint: trim + lowercase), which
			// binds on first report and is compared verbatim
			// afterwards: a padded or uppercase first report would
			// bind that spelling, so the next correctly spelled report
			// reads as a cloned-machine mismatch and answers
			// device_revoked=true for the legitimate device. A
			// whitespace-only report is no identity and must not
			// bind at all, or it poisons the seat identically.
			statusReq.HardwareFingerprint = strings.ToLower(strings.TrimSpace(statusReq.HardwareFingerprint))
		}
		state, machineErr := processStatusMachine(app, tenantID, statusReq, statusBodyParsed)
		if machineErr != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": machineErr.Error(),
			})
		}

		// ── ADR #57 §2.1/§2.2: classify the reported build fingerprint ──
		//
		// The comparison runs SERVER-side, which is the whole point of §2.1: the
		// client reports and does not decide, so patching the comparison out of a
		// client changes nothing here. An absent or malformed report classifies as
		// `unknown` (never `valid`), so deleting the reporting line is itself
		// visible rather than silent.
		//
		// The verdict is recorded for the operator queue; it deliberately does NOT
		// alter this response. §Q4: escalation never becomes an automatic lockout,
		// because a serialization bug or a partially-rolled-out client would
		// otherwise dark every affected till.
		if statusBodyParsed {
			recordBuildIntegrity(app, tenantID, statusReq.MachineID, statusReq.BuildFingerprint)
		}

		// ── Find latest ACTIVE subscription ─────────────────────
		// Only return active subscriptions — expired/revoked/grace_period
		// subscriptions are not the current license state. Without the
		// status filter, a more-recently-created "expired" subscription
		// would shadow an older "active" one (when both share the same
		// starts_at, or the expired one has a later starts_at from a
		// churn that was subsequently reversed).
		subs, err := app.FindRecordsByFilter(
			"subscriptions",
			"tenant_id = {:tenant_id} && status = 'active'",
			"-starts_at", 1, 0,
			map[string]any{"tenant_id": tenantID},
		)
		if err != nil || len(subs) == 0 {
			return statusWithoutActiveSubscription(app, e, tenantID, err, state)
		}

		sub := subs[0]
		tierKey := sub.GetString("tier_key")
		subStatus := sub.GetString("status")

		log.Printf("/status: tenant=%q tier=%s status=%s active=%v device_revoked=%v revoke_performed=%v hardware_verified=%v",
			tenantID, tierKey, subStatus, subStatus == "active", state.deviceRevoked, state.revokePerformed, state.hardwareVerified)
		return e.JSON(http.StatusOK, map[string]any{
			"tenant_id":   tenantID,
			"status":      subStatus,
			"tier":        tierKey,
			"active":      subStatus == "active",
			"expires_at":  sub.GetString("expires_at"),
			"grace_until": sub.GetString("grace_until"),
			// 1g dual-emit: max_locations is the primary name; max_stores
			// is kept for pre-rename clients whose LicenseStatusResponse
			// defaults the quota to 0 when the field is absent — dropping
			// the legacy key would silently report quota 0 to them.
			"max_locations":     sub.GetInt("max_stores"),
			"max_stores":        sub.GetInt("max_stores"),
			"device_revoked":    state.deviceRevoked,
			"revoke_performed":  state.revokePerformed,
			"hardware_verified": state.hardwareVerified,
			"hardware_token":    state.hardwareToken,
			"last_seen_at":      state.lastSeenAt,
		})
	}
}

// mintHardwareToken issues a cryptographically verifiable hardware attestation token (ADR #58 §2.4).
func mintHardwareToken(tenantID, machineID, hwFP string, timestamp int64) string {
	msg := fmt.Sprintf("hw-token-v1:%s:%s:%s:%d", tenantID, machineID, hwFP, timestamp)
	sig, err := signDetached([]byte(msg))
	if err != nil {
		h := sha256.Sum256([]byte(msg))
		return fmt.Sprintf("hwt_%x_%d", h[:16], timestamp)
	}
	if len(sig) > 32 {
		return fmt.Sprintf("hwt_%s_%d", sig[:32], timestamp)
	}
	return fmt.Sprintf("hwt_%s_%d", sig, timestamp)
}
