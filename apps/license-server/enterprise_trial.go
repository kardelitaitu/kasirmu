package main

import (
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	netmail "net/mail"
	"strings"
	"sync"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// enterpriseRedeemMu guards the check-and-redeem critical section of
// handleEnterpriseTrial so a one-time approval code cannot be spent twice
// by parallel requests (B45). Consistent with the other in-process state
// this server keeps (webOtpStore, key-failure trackers, FX cache).
var enterpriseRedeemMu sync.Mutex

// EnterpriseTrialRequest is the JSON body for POST /api/v1/license/enterprise-trial.
type EnterpriseTrialRequest struct {
	// Approval code from the sales team (required for gating).
	ApprovalCode string `json:"approval_code"`
	// Email address for the tenant account (required).
	Email string `json:"email"`
}

// EnterpriseTrialResponse is the JSON response from a successful enterprise
// trial mint. The client feeds the returned key into the standard activation
// flow (POST /api/v1/license/activate) with trial_vertical="enterprise_self_serve".
type EnterpriseTrialResponse struct {
	Status     string `json:"status"`
	LicenseKey string `json:"license_key"`
	Email      string `json:"email"`
	Tier       string `json:"tier_key"`
	Days       int    `json:"days"`
	ExpiresAt  string `json:"expires_at"`
}

// handleEnterpriseTrial returns an HTTP handler for self-serve Enterprise
// trial activation (C4.2, §19).
//
// The endpoint is gated by an approval code stored in the enterprise_approvals
// PocketBase collection. Sales/admins create codes via the admin endpoint.
// On success it:
//  1. Validates the approval code against the enterprise_approvals collection
//  2. Finds or creates the tenant by email
//  3. Mints a trial license key in the license_keys collection
//  4. Marks the approval code as redeemed
//  5. Returns the key for the client to activate via the standard flow
//
// The returned key has is_trial=true and tier_key=enterprise. The client
// must send trial_vertical="enterprise_self_serve" during activation so
// the activation handler mints a 30-day Enterprise trial license.
func handleEnterpriseTrial(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		req, handled, err := parseEnterpriseTrialRequest(e)
		if handled {
			return err
		}

		// ── Rate limit: shared persisted per-IP token bucket (5/hr) ──
		// The redeem endpoint was unthrottled: unlimited probing of the
		// approval-code space (and the 403 vs 409 distinction maps spent
		// codes). Sharing the activation bucket bounds probing to the
		// same budget as the flows that mint trials for real (LSE-18).
		if !ipRateLimiter.allow(e.RealIP()) {
			return e.JSON(http.StatusTooManyRequests, map[string]any{
				"error": "rate limit exceeded, try again later",
			})
		}

		// ── Validate approval code against PocketBase collection ──
		// B45: serialize the check-and-redeem critical section. The status
		// check below and the "redeemed" write at the END of this handler
		// are separated by tenant creation + license-key minting, so
		// concurrent requests carrying the same one-time code all saw
		// "unused" and each received an enterprise trial (reproduced: 2/2
		// racers returned 200). Self-serve enterprise redemptions are low
		// volume, so one mutex is the cheapest correct fix; holding it for
		// the whole mint means the loser observes "redeemed" and gets 409.
		enterpriseRedeemMu.Lock()
		defer enterpriseRedeemMu.Unlock()

		codeRec, err := app.FindFirstRecordByData("enterprise_approvals", "code", req.ApprovalCode)
		if err != nil {
			return e.JSON(http.StatusForbidden, map[string]any{
				"error": "invalid approval code",
			})
		}
		if codeRec.GetString("status") != "unused" {
			return e.JSON(http.StatusConflict, map[string]any{
				"error": "approval code has already been redeemed",
			})
		}

		tenant, handled, err := findOrCreateEnterpriseTenant(app, e, req.Email)
		if handled {
			return err
		}

		// A suspended/revoked tenant cannot activate the minted key;
		// refuse before consuming the one-time code.
		if tenant.GetString("status") != "active" {
			return e.JSON(http.StatusForbidden, map[string]any{
				"error": "tenant account is suspended or revoked",
			})
		}

		// ── Mint trial license key ──────────────────────────────
		licenseKey := generateEnterpriseTrialKey()

		// Get tier quotas for enterprise
		maxStores, maxPOS, allowedTypes := tierQuotas("enterprise", "")

		keyColl, collErr := app.FindCollectionByNameOrId("license_keys")
		if collErr != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "server misconfiguration: license_keys collection not found",
			})
		}
		keyRec := core.NewRecord(keyColl)
		keyRec.Set("key", licenseKey)
		keyRec.Set("tier_key", "enterprise")
		keyRec.Set("status", "unused")
		keyRec.Set("is_trial", true)
		keyRec.Set("expires_at", time.Now().UTC().AddDate(0, 0, 30))
		keyRec.Set("max_stores", maxStores)
		keyRec.Set("max_pos_instances", maxPOS)
		keyRec.Set("allowed_types", allowedTypes)
		keyRec.Set("notes", fmt.Sprintf("Enterprise self-serve trial; approval code %s; tenant %s",
			maskLicenseKey(req.ApprovalCode), tenant.Id))

		if saveErr := app.Save(keyRec); saveErr != nil {
			log.Printf("enterprise-trial: failed to save license key: %v", saveErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to mint trial license key",
			})
		}

		// ── Mark approval code as redeemed ──────────────────────
		codeRec.Set("status", "redeemed")
		if saveErr := app.Save(codeRec); saveErr != nil {
			log.Printf("enterprise-trial: failed to mark code as redeemed: %v", saveErr)
			// LIC-03: fail closed. The code is still "unused", so leaving the
			// minted key behind would let every replay of this request mint
			// another 30-day Enterprise key. Remove the key we just minted and
			// answer 500 so the client retries a redemption that can mint once.
			if delErr := app.Delete(keyRec); delErr != nil {
				log.Printf("enterprise-trial: could not roll back minted key %s: %v",
					maskLicenseKey(licenseKey), delErr)
			}
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to record the redemption, please retry",
			})
		}

		log.Printf("enterprise-trial: code %s accepted, minted key %s for %s (30-day Enterprise trial)",
			maskLicenseKey(req.ApprovalCode), maskLicenseKey(licenseKey), maskEmail(req.Email))

		return e.JSON(http.StatusOK, EnterpriseTrialResponse{
			Status:     "trial_key_minted",
			LicenseKey: licenseKey,
			Email:      req.Email,
			Tier:       "enterprise",
			Days:       30,
			ExpiresAt:  time.Now().UTC().AddDate(0, 0, 30).Format(time.RFC3339),
		})
	}
}

// parseEnterpriseTrialRequest decodes and validates the enterprise
// trial body. When handled is true the refusal response has already
// been written and err is that write's result.
func parseEnterpriseTrialRequest(e *core.RequestEvent) (req EnterpriseTrialRequest, handled bool, err error) {
	// Cap request body at 16KB to prevent OOM via oversized JSON payloads (M4 audit).
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 16*1024)

	// Parse request body
	if err := json.NewDecoder(e.Request.Body).Decode(&req); err != nil {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}

	// Normalize email + approval code (codes are stored uppercase).
	req.Email = strings.ToLower(strings.TrimSpace(req.Email))
	req.ApprovalCode = strings.ToUpper(strings.TrimSpace(req.ApprovalCode))

	// Validate required fields
	if req.ApprovalCode == "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "approval_code is required",
		})
	}
	if req.Email == "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "email is required",
		})
	}

	// A malformed email must refuse here, not 500 at tenant save
	// after the approval code has been checked.
	if addr, err := netmail.ParseAddress(req.Email); err != nil || addr.Address != req.Email {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "invalid email address",
		})
	}

	// Validate approval code format
	if len(req.ApprovalCode) < 8 {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "invalid approval_code format",
		})
	}
	return req, false, nil
}

// findOrCreateEnterpriseTenant finds the tenant by email or creates
// it. When handled is true the refusal response has already been
// written and err is that write's result.
func findOrCreateEnterpriseTenant(app core.App, e *core.RequestEvent, email string) (tenant *core.Record, handled bool, err error) {
	tenant, err = app.FindFirstRecordByData("tenants", "email", email)
	if err != nil {
		// Tenant not found — create one
		tenantColl, collErr := app.FindCollectionByNameOrId("tenants")
		if collErr != nil {
			return nil, true, e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "server misconfiguration: tenants collection not found",
			})
		}
		tenant = core.NewRecord(tenantColl)
		tenant.Set("email", email)
		tenant.Set("phone", "-")
		issuedAPIKey := generateAPIKey()
		apiKeyHash, apiKeyLookup, hashErr := hashAPIKey(issuedAPIKey)
		if hashErr != nil {
			log.Printf("enterprise-trial: failed to hash api_key: %v", hashErr)
			return nil, true, e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to create tenant",
			})
		}
		tenant.Set("api_key", apiKeyHash)
		tenant.Set("api_key_lookup", apiKeyLookup)
		tenant.Set("status", "active")
		if saveErr := app.Save(tenant); saveErr != nil {
			log.Printf("enterprise-trial: failed to save tenant: %v", saveErr)
			return nil, true, e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to create tenant",
			})
		}
	}
	return tenant, false, nil
}

// generateEnterpriseTrialKey creates a license key in the format
// OZ-ENTR-XXXXX-XXXXXXXXXXX where X is alphanumeric. The prefix makes
// enterprise trial keys visually distinguishable from paid keys.
//
// LSE-17: the characters come from the shared randRead CSPRNG seam
// (crypto/rand in production, the same seam every sibling minter
// uses) — the previous
// implementation derived each byte from time.Now().UnixNano()%32 with a
// time.Sleep(1) in between, i.e. clock jitter rather than entropy. These
// keys mint 30-day enterprise trials, so a predictable keyspace would let
// an attacker mint trials without an approval code. The charset is 32
// characters, which divides 256 evenly, so byte%len(charset) is
// bias-free. Failure of crypto/rand is fatal (same policy as
// generateAPIKey): a predictable fallback is worse than crashing.
func generateEnterpriseTrialKey() string {
	const charset = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789" // no I/O/0/1 to avoid ambiguity
	raw := make([]byte, 16)
	if _, err := randRead(raw); err != nil {
		log.Fatalf("randRead failed: %v — cannot generate secure trial key", err)
	}
	key := make([]byte, 16)
	for i := range raw {
		key[i] = charset[int(raw[i])%len(charset)]
	}
	return fmt.Sprintf("OZ-ENTR-%s-%s", string(key[:5]), string(key[5:]))
}
