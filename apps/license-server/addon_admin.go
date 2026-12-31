package main

import (
	"database/sql"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net/http"
	"os"
	"sort"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/pocketbase/pocketbase/core"
)

// AddonPurchaseRequest is the JSON body for POST /api/v1/admin/license-addons.
type AddonPurchaseRequest struct {
	// License key to add the addon to.
	LicenseKey string `json:"license_key"`
	// Addon identifier (e.g. "advanced_analytics", "priority_support").
	AddonID string `json:"addon_id"`
}

// AddonRemoveRequest is the JSON body for DELETE /api/v1/admin/license-addons.
type AddonRemoveRequest struct {
	// License key to remove the addon from.
	LicenseKey string `json:"license_key"`
	// Addon identifier to remove.
	AddonID string `json:"addon_id"`
}

// B44: license_keys.addons is a Max:1024 text column and addon_id had no
// cap at all — one oversized id (or enough small ones) reached Save and
// failed PocketBase's field validation, surfacing a 500 for plainly bad
// admin input (same class as B42's enterprise fields and B30's unknown
// tier_key). Both limits are enforced BEFORE Save, counting RUNES to
// match PocketBase's len([]rune(value)) validator.
const (
	addonIDMax      = 64
	addonsColumnMax = 1024 // must match the license_keys.addons field Max
)

// decodeAddonAdminRequest strictly decodes an add/remove add-on body.
// license_key and addon_id are both required, but a body carrying an
// instruction the struct cannot see must refuse instead of mutating
// anyway: an unknown extra field (e.g. duration_months) used to be
// ignored while the operator believed it constrained the add-on, a
// case-variant key matched only by encoding/json's case-insensitive
// fallback, null fields decoded to "" and refused only by accident of
// the required check without naming the null, wrong-typed fields
// refused as generic invalid JSON, a null body decoded to the zero
// request, and a second trailing JSON object was never read.
// Presence is checked on the raw object because null and absent
// decode identically into the struct, and unmarshalling the whole
// body also refuses trailing data. Mirrors the admin set-region /
// grant-subscription field refusals. Returns a non-empty errMsg
// naming the offending field when the body must refuse 400.
func decodeAddonAdminRequest(e *core.RequestEvent) (licenseKey, addonID, errMsg string) {
	if e.Request.Body == nil {
		return "", "", "invalid JSON body"
	}
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
	raw, readErr := io.ReadAll(e.Request.Body)
	if readErr != nil || strings.TrimSpace(string(raw)) == "" {
		return "", "", "invalid JSON body"
	}
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return "", "", "invalid JSON body"
	}
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		switch name {
		case "license_key", "addon_id":
		default:
			return "", "", "unknown field " + name + " in license-addons body (use license_key or addon_id)"
		}
		if string(fields[name]) == "null" {
			return "", "", name + " must not be null"
		}
		var value string
		if err := json.Unmarshal(fields[name], &value); err != nil {
			return "", "", name + " must be a string"
		}
	}
	if dup := duplicateJSONKey(raw); dup != "" {
		return "", "", "duplicate field " + dup + " in license-addons body"
	}
	var req AddonPurchaseRequest
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&req); err != nil {
		return "", "", "invalid JSON body"
	}
	return req.LicenseKey, req.AddonID, ""
}

// handleAddLicenseAddon returns an HTTP handler for adding an addon to a
// license key (admin-only). This is called after a successful Paddle
// addon purchase webhook.
//
// POST /api/v1/admin/license-addons
func handleAddLicenseAddon(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// ── Authenticate ──────────────────────────────────────
		if !authenticateAdmin(app, e) {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "Authorization: Bearer <api_key> header required",
			})
		}

		// ── Parse request ─────────────────────────────────────
		licenseKey, addonID, errMsg := decodeAddonAdminRequest(e)
		if errMsg != "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": errMsg})
		}
		req := AddonPurchaseRequest{
			LicenseKey: strings.TrimSpace(licenseKey),
			AddonID:    strings.TrimSpace(strings.ToLower(addonID)),
		}

		if req.LicenseKey == "" || req.AddonID == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "license_key and addon_id are required",
			})
		}
		// B44: reject an oversized identifier before it can reach Save.
		if utf8.RuneCountInString(req.AddonID) > addonIDMax {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "addon_id must be at most 64 characters",
			})
		}

		if utf8.RuneCountInString(req.LicenseKey) > 100 {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "license_key must be at most 100 characters",
			})
		}

		// Serialize on the per-key lock activate/renew hold while
		// mutating this same license_keys row, and fetch the row
		// only under it: this handler saves the whole record, so
		// computing from an unlocked snapshot let a concurrent
		// activation (status unused -> activated) or a second
		// add-on mutation landing between fetch and save be
		// overwritten by the stale row — a just-activated key
		// reverted to unused, or a paid add-on vanished while both
		// requests reported success. No tenant lock is held here,
		// so taking the key lock alone cannot invert the
		// tenant -> key lock order activate/renew use.
		unlock := activationLocks.lock(req.LicenseKey)
		defer unlock()

		// ── Find the license key ──────────────────────────────
		keyRec, err := app.FindFirstRecordByData("license_keys", "key", req.LicenseKey)
		if err != nil {
			if errors.Is(err, sql.ErrNoRows) {
				return e.JSON(http.StatusNotFound, map[string]any{
					"error": "license key not found",
				})
			}
			log.Printf("addon-admin: license key lookup failed: %v", err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to look up license key",
			})
		}

		// Dead keys refuse: addons never reach a signed payload, so
		// reporting success on a revoked/expired key is silent
		// non-delivery of a paid add-on. Allowlist fail-closed (an
		// unrecognised status refuses too), and a revoked_at stamp
		// refuses even if the status spelling still reads activated
		// -- the CRL keys off revoked_at, so that row is revoked in
		// effect. Removal stays ungated: cleaning a dead key is safe.
		switch keyRec.GetString("status") {
		case "unused", "activated":
		default:
			return e.JSON(http.StatusConflict, map[string]any{
				"error": "cannot add addon to a revoked or expired license key",
			})
		}
		if !keyRec.GetDateTime("revoked_at").Time().IsZero() {
			return e.JSON(http.StatusConflict, map[string]any{
				"error": "cannot add addon to a revoked or expired license key",
			})
		}

		// ── Check if addon already present ────────────────────
		existingAddons := parseAddonsFromRecord(keyRec)
		for _, a := range existingAddons {
			if strings.EqualFold(a, req.AddonID) {
				return e.JSON(http.StatusConflict, map[string]any{
					"error": "addon already active on this license key",
				})
			}
		}

		// ── Add the addon ─────────────────────────────────────
		existingAddons = append(existingAddons, req.AddonID)
		addonsJSON, marshalErr := json.Marshal(existingAddons)
		if marshalErr != nil {
			log.Printf("addon-admin: failed to serialize addons: %v", marshalErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to add addon to license key",
			})
		}
		// B44: the whole serialized list must still fit the column.
		if utf8.RuneCountInString(string(addonsJSON)) > addonsColumnMax {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "addon limit reached for this license key",
			})
		}
		keyRec.Set("addons", string(addonsJSON))

		if saveErr := app.Save(keyRec); saveErr != nil {
			log.Printf("addon-admin: failed to save addon: %v", saveErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to add addon to license key",
			})
		}

		log.Printf("addon-admin: added addon %q to key %s", req.AddonID, maskLicenseKey(req.LicenseKey))

		return e.JSON(http.StatusOK, map[string]any{
			"status":      "addon_added",
			"license_key": req.LicenseKey,
			"addon_id":    req.AddonID,
			"addons":      existingAddons,
		})
	}
}

// handleRemoveLicenseAddon returns an HTTP handler for removing an addon
// from a license key (admin-only).
//
// DELETE /api/v1/admin/license-addons
func handleRemoveLicenseAddon(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// ── Authenticate ──────────────────────────────────────
		if !authenticateAdmin(app, e) {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "Authorization: Bearer <api_key> header required",
			})
		}

		// ── Parse request ─────────────────────────────────────
		licenseKey, addonID, errMsg := decodeAddonAdminRequest(e)
		if errMsg != "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": errMsg})
		}
		req := AddonRemoveRequest{
			LicenseKey: strings.TrimSpace(licenseKey),
			AddonID:    strings.TrimSpace(strings.ToLower(addonID)),
		}

		if req.LicenseKey == "" || req.AddonID == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "license_key and addon_id are required",
			})
		}

		// B44 parity: the remove path caps addon_id like the add path.
		if utf8.RuneCountInString(req.AddonID) > addonIDMax {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "addon_id must be at most 64 characters",
			})
		}
		if utf8.RuneCountInString(req.LicenseKey) > 100 {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "license_key must be at most 100 characters",
			})
		}

		// Serialize on the per-key lock activate/renew hold while
		// mutating this same license_keys row, and fetch the row
		// only under it: this handler saves the whole record, so
		// computing from an unlocked snapshot let a concurrent
		// activation (status unused -> activated) or a second
		// add-on mutation landing between fetch and save be
		// overwritten by the stale row — a just-activated key
		// reverted to unused, or a paid add-on vanished while both
		// requests reported success. No tenant lock is held here,
		// so taking the key lock alone cannot invert the
		// tenant -> key lock order activate/renew use.
		unlock := activationLocks.lock(req.LicenseKey)
		defer unlock()

		// ── Find the license key ──────────────────────────────
		keyRec, err := app.FindFirstRecordByData("license_keys", "key", req.LicenseKey)
		if err != nil {
			if errors.Is(err, sql.ErrNoRows) {
				return e.JSON(http.StatusNotFound, map[string]any{
					"error": "license key not found",
				})
			}
			log.Printf("addon-admin: license key lookup failed: %v", err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to look up license key",
			})
		}

		// ── Remove the addon ──────────────────────────────────
		existingAddons := parseAddonsFromRecord(keyRec)
		newAddons := make([]string, 0, len(existingAddons))
		found := false
		for _, a := range existingAddons {
			if strings.EqualFold(a, req.AddonID) {
				found = true
				continue
			}
			newAddons = append(newAddons, a)
		}
		if !found {
			return e.JSON(http.StatusNotFound, map[string]any{
				"error": "addon not found on this license key",
			})
		}

		addonsJSON, _ := json.Marshal(newAddons)
		keyRec.Set("addons", string(addonsJSON))

		if saveErr := app.Save(keyRec); saveErr != nil {
			log.Printf("addon-admin: failed to save addon removal: %v", saveErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to remove addon from license key",
			})
		}

		log.Printf("addon-admin: removed addon %q from key %s", req.AddonID, maskLicenseKey(req.LicenseKey))

		return e.JSON(http.StatusOK, map[string]any{
			"status":      "addon_removed",
			"license_key": req.LicenseKey,
			"addon_id":    req.AddonID,
			"addons":      newAddons,
		})
	}
}

// handleListLicenseAddons returns the addons on a specific license key.
//
// GET /api/v1/admin/license-addons?key=OZ-XXXXX
func handleListLicenseAddons(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// ── Authenticate ──────────────────────────────────────
		if !authenticateAdmin(app, e) {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "Authorization: Bearer <api_key> header required",
			})
		}

		key := strings.TrimSpace(e.Request.URL.Query().Get("key"))
		if key == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "key query parameter is required",
			})
		}

		keyRec, err := app.FindFirstRecordByData("license_keys", "key", key)
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{
				"error": "license key not found",
			})
		}

		addons := parseAddonsFromRecord(keyRec)

		return e.JSON(http.StatusOK, map[string]any{
			"license_key": key,
			"tier":        keyRec.GetString("tier_key"),
			"addons":      addons,
			"updated_at":  time.Now().UTC().Format(time.RFC3339),
		})
	}
}

// parseAddonsFromRecord extracts the addons array from a license key record.
// The addons are stored as a JSON string in the "addons" field.
func parseAddonsFromRecord(rec *core.Record) []string {
	raw := rec.GetString("addons")
	if raw == "" {
		return []string{}
	}
	var addons []string
	if err := json.Unmarshal([]byte(raw), &addons); err != nil {
		return []string{}
	}
	return addons
}

// authenticateAdmin reports whether the request is authorized for the
// admin-only addon endpoints: either the OZ_ADMIN_KEY bearer secret, or a
// web session belonging to the admin tenant (OZ_ADMIN_EMAIL, defaulting to
// defaultAdminEmail). It writes NO response — callers reply 401 themselves.
//
// LSE-9 fix: this gate previously accepted ANY valid tenant api_key (the
// old doc comment called it an interim measure) — any activated customer
// could mint enterprise approval codes or mutate add-ons on any license
// key. It now mirrors adminAuth's semantics minus the response writing.
func authenticateAdmin(app core.App, e *core.RequestEvent) bool {
	ip := e.RealIP()
	if adminAuthFailureLimiter.exhausted(ip) {
		return false
	}
	if adminKeyOK(e) {
		return true
	}
	token, err := extractBearerToken(e)
	if err != nil {
		adminAuthFailureLimiter.allow(ip)
		return false
	}
	tenantID := webOtpStore.getSession(hashWebToken(token))
	if tenantID == "" {
		adminAuthFailureLimiter.allow(ip)
		return false
	}
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		adminAuthFailureLimiter.allow(ip)
		return false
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
	adminAuthFailureLimiter.allow(ip)
	return false
}
