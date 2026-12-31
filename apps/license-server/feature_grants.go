package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"reflect"
	"sort"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tools/types"
)

// FeatureGrantKeys is the authoritative allowlist of feature keys an admin may
// set through the D2 feature-grants authoring endpoint. It contains ONLY the
// FIVE boolean supports_* AvailabilityFeature names, mirroring the client's
// AvailabilityFeature::as_str() vocabulary in
// crates/kasirmu-core/src/availability.rs.
//
// Quota-named features (sales_history_days, locations, staff_users,
// pos_instances, warehouses) are DELIBERATELY EXCLUDED: the wire field is
// map[string]bool, and a boolean grant on a QUANTITY feature is semantically
// incoherent — you cannot "grant beyond tier" a number with true/false. Quota
// overrides are a separate, currently-unspecced surface. Do NOT "complete"
// this list by appending the quota keys; extend the wire contract first.
var FeatureGrantKeys = []string{
	"supports_qris",
	"supports_analytics",
	"supports_loyalty",
	"supports_daily_dashboard",
	"supports_cloud_sync",
}

// quotaFeatureKeys are the QUANTITY features intentionally absent from
// FeatureGrantKeys. A request naming one is rejected with a specific message
// (a coherent idea, just not this surface) rather than a generic "unknown
// key", so callers can tell the two apart.
var quotaFeatureKeys = map[string]bool{
	"sales_history_days": true,
	"locations":          true,
	"staff_users":        true,
	"pos_instances":      true,
	"warehouses":         true,
}

// isValidFeatureGrantKey reports whether key is an authorable boolean feature.
func isValidFeatureGrantKey(key string) bool {
	for _, k := range FeatureGrantKeys {
		if k == key {
			return true
		}
	}
	return false
}

// isQuotaFeatureKey reports whether key is a known quantity feature that the
// endpoint declines to author (see quotaFeatureKeys).
func isQuotaFeatureKey(key string) bool {
	return quotaFeatureKeys[key]
}

// featureGrantsForTenant returns the persisted per-feature grants for a
// tenant's current live subscription (most recent by starts_at), or nil if
// none are set. It is consulted at every signSubscription build site so an
// admin-authored grant (D2 authoring endpoint) survives the next
// renew/resume/webhook re-sign instead of being silently dropped.
//
// "Live" includes grace_period and paused, not only active: the graft
// sites run while the row being re-signed is still in those states in
// the DB (admin renew reactivates a grace row in memory and grafts
// before Save; resume grafts while the row is still paused), so an
// active-only lookup dropped the grants -- withholds included -- from
// the freshly signed payload. Expired/revoked rows do not graft: their
// grants must not resurrect onto a later purchase.
//
// The returned map is keyed ONLY by the boolean supports_* feature names (see
// FeatureGrantKeys); quota-named features are never stored here.
// filterFeatureGrants drops every key outside the boolean allowlist.
// The admin endpoint validates on write, but persisted rows can also be
// written through the PocketBase admin UI or a manual DB edit, and the
// read path grafts the map into a SIGNED payload — the allowlist must
// hold at signing time, not only at authoring time.
func filterFeatureGrants(in map[string]bool) map[string]bool {
	out := make(map[string]bool, len(in))
	for k, v := range in {
		if isValidFeatureGrantKey(k) {
			out[k] = v
		}
	}
	return out
}

// withheldFeatureGrants is the fail-closed grant set: every grantable
// feature explicitly withheld. Used when stored grants exist but cannot
// be read — returning nil there would silently drop an admin's
// withhold (false) instructions and re-enable the feature.
func withheldFeatureGrants() map[string]bool {
	out := make(map[string]bool, len(FeatureGrantKeys))
	for _, k := range FeatureGrantKeys {
		out[k] = false
	}
	return out
}

// featureGrantsMarshal is the fault-injection seam for the stored-
// grants serialize arm: a JSONRaw read back from the DB cannot fail to
// marshal, so without a seam the fail-closed withhold on unreadable
// grants is unprovable. Production never reassigns it.
var featureGrantsMarshal = json.Marshal

func featureGrantsForTenant(app core.App, tenantID string) map[string]bool {
	if tenantID == "" {
		return nil
	}
	subs, err := app.FindRecordsByFilter("subscriptions",
		"tenant_id = {:tid} && (status = 'active' || status = 'grace_period' || status = 'paused')", "-starts_at", 1, 0,
		map[string]any{"tid": tenantID})
	if err != nil {
		log.Printf("feature grants: subscription lookup failed, withholding all grantable features: %v", err)
		return withheldFeatureGrants()
	}
	if len(subs) == 0 {
		return nil
	}
	raw := subs[0].Get("feature_grants")
	// Unset reads back as an empty JSONRaw (SQL NULL, or no field at
	// all on a pre-D2 volume), never a nil interface — check both so
	// "no admin instruction" is explicit instead of falling through
	// the marshal/unmarshal of "null".
	if jr, ok := raw.(types.JSONRaw); raw == nil || (ok && len(jr) == 0) {
		return nil
	}
	b, err := featureGrantsMarshal(raw)
	if err != nil {
		log.Printf("feature grants: stored grants unreadable, withholding all grantable features: %v", err)
		return withheldFeatureGrants()
	}
	stored := map[string]bool{}
	if err := json.Unmarshal(b, &stored); err != nil {
		log.Printf("feature grants: stored grants malformed, withholding all grantable features: %v", err)
		return withheldFeatureGrants()
	}
	if len(stored) == 0 {
		return nil
	}
	out := filterFeatureGrants(stored)
	if len(out) == 0 {
		// A non-empty stored map with no allowlisted key is corrupt
		// or foreign data, not an explicit clear (that is {}).
		log.Printf("feature grants: stored grants hold no allowlisted key, withholding all grantable features")
		return withheldFeatureGrants()
	}
	return out
}

// SetFeatureGrantsRequest is the JSON body for
// POST /api/v1/admin/subscriptions/{id}/feature-grants (Phase D2).
//
// grants maps a canonical feature key (one of FeatureGrantKeys — the five
// boolean supports_* AvailabilityFeature names) to a bool instruction:
//   - true  => grant the feature beyond the tier's own answer
//   - false => withhold the feature even where the tier would allow
//   - absent => leave the tier's own answer in place (clears it if present)
//
// No quota-named keys are accepted (sales_history_days, locations, staff_users,
// pos_instances, warehouses): the wire field is map[string]bool and a boolean
// grant on a QUANTITY feature is incoherent. Quota overrides are a separate,
// unspecced surface.
//
// Idempotent by design: re-POSTing the same grants is a no-op state change
// (the re-sign produces the same signed_payload), and POSTing a subset drops
// the omitted keys from the persisted map. Pre-first-activation authoring (a
// grant on a tenant with no subscription yet) is not a current flow; if it
// ever becomes one, it is an extension layered on top of this endpoint, not a
// change to it.
// Grants is map[string]*bool, not map[string]bool, so the three
// spellings stay distinguishable: a missing or null grants field
// decodes to a nil map (no instruction — refused, since treating it
// as a clear would silently drop an admin's withhold instructions
// and re-enable the feature), an explicit {} decodes to an empty
// non-nil map (the deliberate clear), and a null value for one key
// decodes to a nil *bool (refused, rather than Go's bool decoder
// silently reading it as a false withhold nobody asked for).
type SetFeatureGrantsRequest struct {
	Grants map[string]*bool `json:"grants"`
}

// SetFeatureGrantsResponse is returned on success.
type SetFeatureGrantsResponse struct {
	SubscriptionID string          `json:"subscription_id"`
	Grants         map[string]bool `json:"grants"`
	SignedPayload  string          `json:"signed_payload"`
}

// decodeSetFeatureGrantsRequest strictly decodes a feature-grants
// body. Only the exact {"grants":{...}} spelling may mutate
// entitlements: an unknown extra field (e.g. expires_at, which an
// operator would believe time-limits the grant) used to be ignored
// while the grant persisted permanently, a case-variant "Grants" key
// matched only by encoding/json's case-insensitive fallback, a second
// trailing JSON object was never read (so a trailing clear silently
// did not happen), and duplicate keys resolved by decoder accident --
// a duplicated "grants" merged into one map instead of either
// instruction, and a duplicated feature key silently picked one of
// two conflicting instructions. Presence and spelling are checked on
// the raw object because the struct decode cannot see any of those,
// and unmarshalling the whole body also refuses trailing data.
// Mirrors the license-addons / set-region strict-field refusals.
// Returns a non-empty errMsg naming the offending field when the body
// must refuse 400. A missing or null grants field still decodes to a
// nil map and is refused by the caller with its dedicated message.
func decodeSetFeatureGrantsRequest(e *core.RequestEvent) (SetFeatureGrantsRequest, string) {
	var req SetFeatureGrantsRequest
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
	raw, readErr := io.ReadAll(e.Request.Body)
	if readErr != nil || strings.TrimSpace(string(raw)) == "" {
		return req, "invalid JSON body"
	}
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return req, "invalid JSON body"
	}
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		if name != "grants" {
			return req, "unknown field " + name + " in feature-grants body (use grants)"
		}
	}
	if dup := duplicateJSONKey(raw); dup != "" {
		return req, "duplicate field " + dup + " in feature-grants body"
	}
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&req); err != nil {
		return req, "invalid JSON body"
	}
	return req, ""
}

// duplicateJSONKey returns the first object key that appears twice in
// raw, at any nesting level, or "" if there is none. The body has
// already unmarshalled successfully when this runs, so the token
// walk cannot fail on shape; any token error simply ends the scan
// and the struct decode that follows refuses the body.
func duplicateJSONKey(raw []byte) string {
	dec := json.NewDecoder(bytes.NewReader(raw))
	dup, _ := scanJSONValueForDuplicateKey(dec)
	return dup
}

func scanJSONValueForDuplicateKey(dec *json.Decoder) (string, error) {
	tok, err := dec.Token()
	if err != nil {
		return "", err
	}
	delim, ok := tok.(json.Delim)
	if !ok {
		return "", nil
	}
	switch delim {
	case '{':
		seen := make(map[string]bool)
		for dec.More() {
			keyTok, err := dec.Token()
			if err != nil {
				return "", err
			}
			key, _ := keyTok.(string)
			if seen[key] {
				return key, nil
			}
			seen[key] = true
			if dup, err := scanJSONValueForDuplicateKey(dec); dup != "" || err != nil {
				return dup, err
			}
		}
		_, err := dec.Token()
		return "", err
	case '[':
		for dec.More() {
			if dup, err := scanJSONValueForDuplicateKey(dec); dup != "" || err != nil {
				return dup, err
			}
		}
		_, err := dec.Token()
		return "", err
	}
	return "", nil
}

// handleAdminSetFeatureGrants returns the handler for POST
// /api/v1/admin/subscriptions/{id}/feature-grants (Phase D2).
//
// Requires admin auth (authenticateAdmin: OZ_ADMIN_KEY bearer or admin web
// session — the same gate as the other admin endpoints). It validates the
// requested keys against FeatureGrantKeys, persists the cleaned map to
// subscriptions.feature_grants, and RE-SIGNS the subscription immediately so
// the client picks the grant up on its next /status. Without the immediate
// re-sign the grant would stay dormant until the next natural renew/resume/
// webhook re-sign (a surprise; see D2 amendment 2). Idempotent: re-POSTing the
// same grants updates the one existing subscription row and produces the same
// signed_payload — no duplicate rows.
func handleAdminSetFeatureGrants(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !authenticateAdmin(app, e) {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "Authorization: Bearer <admin_key> header required",
			})
		}

		subID := e.Request.PathValue("id")
		if subID == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "subscription id required"})
		}

		sub, err := app.FindRecordById("subscriptions", subID)
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "subscription not found"})
		}

		if e.Request.Body == nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "JSON body required"})
		}
		req, errMsg := decodeSetFeatureGrantsRequest(e)
		if errMsg != "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": errMsg})
		}

		if req.Grants == nil {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "grants field is required (send {\"grants\":{}} to clear all grants)",
			})
		}

		// Validate the requested keys against the authoritative allowlist.
		cleaned := make(map[string]bool)
		for k, v := range req.Grants {
			if !isValidFeatureGrantKey(k) {
				// Distinguish quota-named keys (a coherent-but-unspecced request)
				// from junk so the caller gets an actionable message.
				if isQuotaFeatureKey(k) {
					return e.JSON(http.StatusBadRequest, map[string]any{
						"error": "quota overrides are a separate unspecced surface; only boolean supports_* feature keys may be granted here (got " + k + ")",
					})
				}
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "unknown feature key: " + k + " (must be one of supports_qris, supports_analytics, supports_loyalty, supports_daily_dashboard, supports_cloud_sync)",
				})
			}
			if v == nil {
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "grant value for " + k + " must be true or false, not null",
				})
			}
			cleaned[k] = *v
		}

		// Serialize on the per-tenant lock the tenant-facing
		// renew/pause/resume paths and admin renew/tier-override
		// hold, and re-fetch the subscription under it: this handler
		// saves the whole record and re-signs from its fields, so
		// the unlocked fetch above (existence + tenant id only) let
		// a concurrent subscription write — renewal expiry, tier
		// quotas, pause — land between fetch and save and be
		// overwritten by the stale snapshot, with the re-signed
		// payload enshrining the stale values. Mirrors
		// handleAdminRenew (admin_dashboard.go).
		unlock := tenantLocks.lock(sub.GetString("tenant_id"))
		defer unlock()

		fresh, err := app.FindRecordById("subscriptions", subID)
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "subscription not found"})
		}
		sub = fresh

		// Fail closed on an unrecognised status (future schema
		// value, legacy/imported row, empty): persisting grants and
		// immediately re-signing would mint a fresh signed payload
		// carrying those grants for a status nobody has mapped --
		// the same resurrection-by-spelling the tier-override/renew
		// default arms refuse (admin_dashboard.go), mirroring
		// mapPaddleStatus. Known statuses keep their current
		// behaviour (grants on grace_period are live through the
		// grace window; a withhold on a known non-active status is
		// a deliberate admin instruction).
		switch sub.GetString("status") {
		case "active", "grace_period", "paused", "expired", "revoked":
		default:
			return e.JSON(http.StatusConflict, map[string]any{"error": "subscription status is not recognised; refusing to set feature grants"})
		}

		// Persist the canonical source. Store exactly what was requested so a
		// re-POST of the same map is idempotent (same persisted value).
		sub.Set("feature_grants", cleaned)

		// Re-sign immediately (D2 amendment 2) so the grant is live on the next
		// /status rather than dormant until the next natural re-sign.
		if err := resignSubscriptionWithGrants(app, sub, cleaned); err != nil {
			log.Printf("/admin/subscriptions/%s/feature-grants: resign failed: %v", subID, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "failed to re-sign subscription"})
		}
		if err := app.Save(sub); err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "failed to persist feature grants"})
		}

		return e.JSON(http.StatusOK, SetFeatureGrantsResponse{
			SubscriptionID: sub.Id,
			Grants:         cleaned,
			SignedPayload:  sub.GetString("signed_payload"),
		})
	}
}

// resignSignSubscription is the fault-injection seam for the re-sign
// arm: with a loaded RSA key signSubscription cannot fail, so without
// a seam the handler's fail-closed 500 (grants not persisted when the
// re-sign fails) is unprovable. Production never reassigns it.
var resignSignSubscription = signSubscription

// resignSubscriptionWithGrants rebuilds the SubscriptionPayload from a stored
// subscription record, grafts the supplied feature grants onto it, re-signs,
// and writes the new signed_payload + signature back onto the record. It is
// the single shared re-sign path for D2 authoring so the emitted payload shape
// stays identical to every other re-sign site (tier/quota/expiry faithful,
// IssuedAt refreshed). The supplied grants map is the authoritative source:
// an empty map yields an omitempty-elided features block.
func resignSubscriptionWithGrants(app core.App, sub *core.Record, grants map[string]bool) error {
	payload := SubscriptionPayload{
		TenantID:        sub.GetString("tenant_id"),
		TierKey:         sub.GetString("tier_key"),
		Status:          sub.GetString("status"),
		MaxLocations:    sub.GetInt("max_stores"),
		MaxPOSInstances: sub.GetInt("max_pos_instances"),
		AllowedTypes:    parseAllowedTypesJSON(sub.GetString("allowed_types")),
		StartsAt:        formatDateField(sub, "starts_at"),
		ExpiresAt:       formatDateField(sub, "expires_at"),
		GraceUntil:      formatDateField(sub, "grace_until"),
		IssuedAt:        time.Now().UTC().Format(time.RFC3339),
		// Filter again at the signing site: this helper is the last
		// door before the signature, whatever the caller assembled.
		Features: filterFeatureGrants(grants),
	}
	// Idempotence: a re-POST of the same grants must produce the same
	// signed_payload. IssuedAt is the only field that moves between
	// identical re-signs, so when the stored payload already carries
	// exactly these values, keep it (and its signature) instead of
	// minting a fresh issued_at -- otherwise a re-POST straddling a
	// second boundary changes the payload it claims is unchanged.
	// The comparison must run on the normalized (signed) form: the
	// stored payload passed through signSubscription, which mirrors
	// max_locations into max_stores, while this build site leaves
	// MaxStores unset -- comparing the raw form never matches and
	// the guard silently never fires.
	payload.normalizeForSigning()
	if existing := sub.GetString("signed_payload"); existing != "" && sub.GetString("signature") != "" {
		var stored, fresh map[string]any
		freshJSON, marshalErr := json.Marshal(payload)
		if marshalErr == nil && json.Unmarshal([]byte(existing), &stored) == nil &&
			json.Unmarshal(freshJSON, &fresh) == nil {
			delete(stored, "issued_at")
			delete(fresh, "issued_at")
			if reflect.DeepEqual(stored, fresh) {
				return nil
			}
		}
	}
	payloadStr, signature, err := resignSignSubscription(payload)
	if err != nil {
		return err
	}
	sub.Set("signed_payload", payloadStr)
	sub.Set("signature", signature)
	return nil
}

// ensureFeatureGrantsField adds the feature_grants json field to the
// subscriptions collection on existing pb_data volumes that predate Phase D2.
// Fresh boots get it from the embedded pb_schema.json; this is the idempotent
// in-place upgrade so the D2 authoring endpoint and the build-site grafts can
// read/write the persisted grant map on every deployment. No-op once present.
func ensureFeatureGrantsField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		return fmt.Errorf("subscriptions collection not found: %w", err)
	}
	if collection.Fields.GetByName("feature_grants") != nil {
		return nil
	}
	collection.Fields.Add(&core.JSONField{
		Name: "feature_grants",
		Help: "Per-feature boolean grants authored by an admin (Phase D2). Keys are restricted to the five supports_* AvailabilityFeature names; quota-named features are excluded.",
	})
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add feature_grants field: %w", err)
	}
	log.Println("migrated subscriptions collection: added feature_grants field")
	return nil
}
