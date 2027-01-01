package main

// Tenant lifecycle management endpoints (ADR #42 Phase 4) — admin-side
// operations that go beyond the Phase 3 status flips: contact edit,
// per-device revoke, manual subscription grant, and a guarded cascade
// delete. All endpoints go through adminAuth (Bearer OZ_ADMIN_KEY or an
// admin web session) exactly like the Phase 3 endpoints.
//
// Endpoints:
//
//	PATCH  /api/v1/admin/tenants/{id}                           — edit email/phone
//	POST   /api/v1/admin/tenants/{id}/devices/{deviceId}/revoke — revoke one device
//	POST   /api/v1/admin/tenants/{id}/grant-subscription        — manual subscription (transfer-paid customers)
//	DELETE /api/v1/admin/tenants/{id}                           — guarded cascade delete

import (
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"sort"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// adminEmailTarget resolves the deployment's admin email for the
// tenant-lifecycle guards: OZ_ADMIN_EMAIL trimmed, and ok=false when the
// operator set nothing (absent, empty, or whitespace-only).
//
// It DELIBERATELY does NOT apply the compiled defaultAdminEmail. The old
// inline fallback made "unset" indistinguishable from "set to the literal
// address in the binary", which is why an unset env silently protected a
// row nobody named and left every other row editable. A guard that needs to
// know whether the deployment declared an admin identity must get that
// false, so it can fail closed on it.
//
// TRIM, and that is a behaviour change: the readers of this variable
// disagree today — admin_dashboard.go:87 already TrimSpaces its env read
// while web_password.go:176 does not. Trimming here moves the guard toward
// the refusing side (a padded env value now resolves to the address the
// operator meant instead of matching nothing), which is the direction that
// cannot cost an operator the protection.
func adminEmailTarget() (string, bool) {
	v := strings.TrimSpace(os.Getenv("OZ_ADMIN_EMAIL"))
	if v == "" {
		return "", false
	}
	return v, true
}

// adminEmailTargetWithDefault is the reservation-side resolution:
// OZ_ADMIN_EMAIL trimmed, falling back to the compiled defaultAdminEmail. It
// exists so reservedAdminEmails (web_otp.go) can build the set, and it is now
// LOAD-BEARING FOR THREE CONSUMERS — the signup reservation, the
// isAdminTenantRecord guard and the rename-target check in
// handleAdminUpdateTenant all reach the address through it. A later cleanup
// that deletes this wrapper and points those callers at adminEmailTarget
// instead would silently narrow the guard to the env side and reopen BOTH
// faults this file has now had: the phantom-403 outage on every ordinary row
// and the rename-into-admin mint path.
//
// It is kept separate from adminEmailTarget on purpose: the set needs a value
// that is never unknown, while the resolver that reports whether the operator
// NAMED an address has to be able to say no.
func adminEmailTargetWithDefault() string {
	if v, ok := adminEmailTarget(); ok {
		return v
	}
	return defaultAdminEmail
}

// isAdminTenantRecord reports whether the record carries one of the
// deployment RESERVED admin addresses — the account adminAuth maps sessions
// to. Its email must never change (it would break the auth mapping) and it
// must never be deleted (it would lock every admin session out).
//
// ONE SET, ONE READER: membership is tested against reservedAdminEmails
// (web_otp.go) — OZ_ADMIN_EMAIL trimmed UNION the compiled defaultAdminEmail,
// lowercase, reached through adminEmailTargetWithDefault. The signup
// reservation, this guard and the rename-target check in
// handleAdminUpdateTenant all read that one function, so the two-resolver
// split cannot come back: there is no reservation address and no guard
// address, only the set.
//
// The guard is deliberately a SUPERSET of what authentication anchors on.
// Auth picks ONE address (env, else the compiled default); the guard protects
// that address AND the compiled default when the env names elsewhere. That is
// the safe direction — a row auth would never map a session to can still
// refuse to be renamed or deleted, while a row auth WOULD map to is always
// protected.
//
// WHY NOT "protect every row when the env is unset", which is what this
// function did for exactly one commit: on a default deploy the admin identity
// is NOT unknown, because auth anchors on the compiled default. Blanket
// refusal was therefore not caution, it was an outage — every offboarding
// delete answered 403 and every email rename 400 on rows that are provably
// not the admin tenant, and the admin SPA renders a 403 as a global Access
// denied screen (admin-utils.js treats 401 and 403 alike), so the operator
// lost the whole content pane rather than one button. Refusing on an unset
// variable protected nothing that the set does not already protect.
//
// PARKED, do not reuse for authentication: the auth-semantics wave may change
// what an unset OZ_ADMIN_EMAIL does at the GATE. Routing adminAuth through
// this function, or adding a parameter that would let it, would silently pick
// one of the two semantics. Authentication sites keep their own inline
// resolution until that wave lands.
func isAdminTenantRecord(tenant *core.Record) bool {
	return reservedAdminEmails()[normalizeEmail(tenant.GetString("email"))]
}

// parseAllowedTypesJSON decodes the subscriptions.allowed_types JSON
// column back into the slice the signed payload needs.
func parseAllowedTypesJSON(s string) []string {
	if s == "" {
		return nil
	}
	var types []string
	if err := json.Unmarshal([]byte(s), &types); err != nil {
		return nil
	}
	return types
}

// parseInclusiveDate parses "YYYY-MM-DD" into the END of that UTC day
// (23:59:59Z) — the operator intent for an expiry date is "paid through
// that day", not "cut off at midnight of the day before".
func parseInclusiveDate(s string) (time.Time, error) {
	t, err := time.Parse("2006-01-02", s)
	if err != nil {
		return time.Time{}, err
	}
	return time.Date(t.Year(), t.Month(), t.Day(), 23, 59, 59, 0, time.UTC), nil
}

// ── PATCH /api/v1/admin/tenants/{id} ──────────────────────────────

// tenantUpdateRequest is the body for the contact-edit endpoint. Either
// field may be omitted; sending neither is a 400 (no-op PATCH is a bug).
type tenantUpdateRequest struct {
	Email string `json:"email"`
	Phone string `json:"phone"`
}

// handleAdminUpdateTenant edits a tenant's contact details.
// Email changes are normalized, validated, and uniqueness-checked (409 on
// collision). The admin tenant's email is immutable (adminAuth maps to it).
// lockAndRefetchTenant takes the per-tenant lock and re-fetches the
// tenant row under it, so a handler that saves the whole record edits
// the fresh row rather than a snapshot fetched before the lock. The
// caller defers unlock only when handled is false.
func lockAndRefetchTenant(app core.App, e *core.RequestEvent, tenantID string) (*core.Record, func(), error, bool) {
	unlock := tenantLocks.lock(tenantID)
	fresh, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		unlock()
		return nil, nil, e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"}), true
	}
	return fresh, unlock, nil, false
}

func handleAdminUpdateTenant(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}
		if e.Request.Body == nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "JSON body required"})
		}
		var req tenantUpdateRequest
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
		raw, readErr := io.ReadAll(e.Request.Body)
		if readErr != nil || strings.TrimSpace(string(raw)) == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		// Either field may be omitted, and an explicit "" reads as
		// omitted. A body carrying an instruction the struct cannot
		// see must refuse instead of editing anyway: a misspelled
		// "emial" used to apply the phone half while the rename
		// silently never happened, an unknown field (e.g. status)
		// was ignored while the operator believed it set, null
		// email/phone decoded to "" and read as omitted while the
		// other half applied, and a whitespace-only phone silently
		// cleared the stored number ("" means omitted, "   " meant
		// erase). Presence is checked on the raw object because
		// null and absent decode identically into the struct, and
		// unmarshalling the whole body also refuses a second
		// trailing JSON object. Mirrors the admin
		// grant-subscription field refusals below.
		var fields map[string]json.RawMessage
		if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		names := make([]string, 0, len(fields))
		for name := range fields {
			names = append(names, name)
		}
		sort.Strings(names)
		for _, name := range names {
			switch name {
			case "email", "phone":
			default:
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "unknown field " + name + " in update-tenant body (use email or phone)",
				})
			}
			if string(fields[name]) == "null" {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must not be null"})
			}
			var value string
			if err := json.Unmarshal(fields[name], &value); err != nil {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must be a string"})
			}
			if value != "" && strings.TrimSpace(value) == "" {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must not be blank"})
			}
		}
		if dup := duplicateJSONKey(raw); dup != "" {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "duplicate field " + dup + " in update-tenant body",
			})
		}
		dec := json.NewDecoder(strings.NewReader(string(raw)))
		dec.DisallowUnknownFields()
		if err := dec.Decode(&req); err != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		if req.Email == "" && req.Phone == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "nothing to update"})
		}

		// Serialize on the per-tenant lock the tenant-facing
		// renew/pause/resume paths and admin activate/revoke/renew/
		// tier-override/grant hold, and re-fetch the tenant row under
		// it: this handler saves the whole record, so editing the
		// snapshot fetched above let a concurrent tenant-row write
		// (revoke/activate status flip, grant un-revoke, region move)
		// landing between fetch and save be overwritten by the stale
		// snapshot — a phone edit racing a revoke silently restored
		// status=active. The fetch above only proves existence for
		// the 404/body-validation order; the row edited and saved
		// below is the one re-fetched here, so oldEmail and the
		// admin-tenant guard also read the fresh row. Mirrors
		// handleAdminGrantSubscription below.
		fresh, unlock, handledErr, handled := lockAndRefetchTenant(app, e, tenant.Id)
		if handled {
			return handledErr
		}
		defer unlock()
		tenant = fresh

		oldEmail := normalizeEmail(tenant.GetString("email"))

		if req.Email != "" && !strings.EqualFold(normalizeEmail(req.Email), tenant.GetString("email")) {
			if isAdminTenantRecord(tenant) {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": "admin tenant email cannot be changed"})
			}
			email := normalizeEmail(req.Email)
			if !isValidEmail(email) {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid email"})
			}
			// Email is the tenant's primary lookup — a collision would
			// silently merge two accounts' views.
			//
			// The lookup error is NOT treated as "no duplicate": a failed
			// read cannot prove the address is free, and continuing would
			// either let the save hit the unique index for a misleading
			// "update failed" or, if that index is ever dropped, merge two
			// accounts. Fail closed with a 500 and change nothing.
			dupes, dupErr := app.FindRecordsByFilter("tenants", "email = {:email}", "", 1, 0,
				map[string]any{"email": email})
			if dupErr != nil {
				log.Printf("/admin/tenants/%s (patch): email uniqueness lookup failed: %v", tenant.Id, dupErr)
				return e.JSON(http.StatusInternalServerError, map[string]any{"error": "failed to check email uniqueness"})
			}
			if len(dupes) > 0 {
				return e.JSON(http.StatusConflict, map[string]any{"error": "email already in use"})
			}
			// ── The mint path, closed ─────────────────────────────────
			// Renaming an ordinary row ONTO a reserved admin address is
			// how a tenant becomes the admin tenant without anyone
			// touching a server: adminAuth maps a session by an EqualFold
			// comparison on the resolved address, so whichever row holds
			// that address holds the admin identity. Nothing on this path
			// checked the TARGET — the guard above looks only at the
			// source row, and the createTenant reservation gates SIGNUP,
			// so it never sees a rename. Only the unoccupied case reaches
			// here: if some row already held the address, the 409 above
			// answered. Fail-closed masked this, because while every
			// rename 400ed nobody attempted the one that mattered.
			if reservedAdminEmails()[email] {
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "email is reserved for the deployment admin identity",
				})
			}
			tenant.Set("email", email)
		}
		if req.Phone != "" {
			phone := strings.TrimSpace(req.Phone)
			if len([]rune(phone)) > 32 || strings.ContainsAny(phone, "\r\n\t") {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid phone"})
			}
			for _, c := range phone {
				if !(c >= '0' && c <= '9' || c == '+' || c == ' ' || c == '-' || c == '(' || c == ')') {
					return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid phone"})
				}
			}
			if phone != tenant.GetString("phone") {
				tenant.Set("phone", phone)
			}
		}
		if err := app.Save(tenant); err != nil {
			log.Printf("/admin/tenants/%s (patch): save failed: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "update failed"})
		}
		if normalizeEmail(tenant.GetString("email")) != oldEmail {
			// Email is the login identity: sessions and pending OTP
			// codes minted for the old address die with the rename.
			webOtpStore.deleteSessionsForTenant(tenant.Id)
			webExchangeStore.deleteForTenant(tenant.Id)
			webOtpStore.deleteCode(oldEmail)
		}
		log.Printf("/admin/tenants/%s (patch): tenant %s contact updated", tenant.Id, maskEmail(tenant.GetString("email")))
		return e.JSON(http.StatusOK, map[string]any{
			"tenant": map[string]any{
				"id":    tenant.Id,
				"email": tenant.GetString("email"),
				"phone": tenant.GetString("phone"),
			},
		})
	}
}

// adminActor names who performed an admin action, for the audit trail.
//
// There are two ways to satisfy adminAuth and they are not equivalent, so the
// audit row must not blur them: the shared admin key is server-to-server (a
// script or the cloud server), while a web session belongs to a named admin
// tenant. Recording "admin" for both would lose the one distinction an
// incident review actually asks about — a human, or automation.
//
// Never fails: an unresolvable case records the mechanism, not empty, because
// an audit row that cannot say who is still better than one that says nobody.
func adminActor(e *core.RequestEvent) string {
	if adminKeyOK(e) {
		return "admin-key"
	}
	token, err := extractBearerToken(e)
	if err != nil {
		return "admin-session"
	}
	tenantID := webOtpStore.getSession(hashWebToken(token))
	if tenantID == "" {
		return "admin-session"
	}
	return "admin-session:" + tenantID
}

// ── POST /api/v1/admin/tenants/{id}/region ────────────────────────

// regionUpdateRequest is the body for the admin region change.
type regionUpdateRequest struct {
	// Target residency region; must be a member of the closed set.
	Region string `json:"region"`
	// Reason for the move (required — this is the audit trail).
	Reason string `json:"reason"`
}

// handleAdminSetRegion moves a tenant's RESIDENCY region.
//
// ADR #59 §2.1a: region is an administrator action, never tenant self-service,
// because the only thing that would make self-service safe is knowing whether
// the tenant has business data yet — a check that spans the cloud's rows and
// every local SQLite database that has not synced, so it is expensive, racy,
// and worse than the feature it would guard. A human is the guard.
//
// The MARKET anchor is untouched: that is legal_entities.country_code on the
// tenant's own database and stays an ordinary settings edit. This endpoint
// moves data residency, which is why it is admin-only (ADR #59 §2.2).
//
// Idempotent: a tenant already in the requested region is a no-op returning
// 200, not an error — the model is handleAdminRevokeDevice's idempotency, so a
// retried or double-clicked request cannot fail for being already-true.
//
// NOT the migration orchestration. ADR #59 §2.1a step 4: with one region the
// data move, terminal home_region rewrite and token re-issue are all no-ops,
// so building them now would be untestable code. This handler performs the
// one step that IS real — the field write, last, after a reason is recorded —
// and the orchestration is added when the second region exists.
func handleAdminSetRegion(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}
		if e.Request.Body == nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "JSON body required"})
		}
		req, target, handled, err := parseRegionUpdateRequest(e)
		if handled {
			return err
		}

		// Serialize on the per-tenant lock the tenant-facing
		// renew/pause/resume paths and admin activate/revoke/renew/
		// tier-override/grant/contact-edit hold, and re-fetch the
		// tenant row under it: this handler saves the whole record,
		// so moving the snapshot fetched above let a concurrent
		// tenant-row write (revoke/activate status flip, grant
		// un-revoke, contact edit) landing between fetch and save be
		// overwritten by the stale snapshot — a region move racing a
		// revoke silently restored status=active, and the idempotent
		// already-there check below read the stale region. The fetch
		// above only proves existence for the 404/body-validation
		// order; the row checked, audited and saved below is the one
		// re-fetched here. Mirrors handleAdminUpdateTenant above.
		fresh, unlock, handledErr, handled := lockAndRefetchTenant(app, e, tenant.Id)
		if handled {
			return handledErr
		}
		defer unlock()
		tenant = fresh

		// An EMPTY stored region is "not yet set", not "already global". Those
		// are different states and merging them would make the write
		// unreachable for exactly the rows that need it: a tenant that
		// predates the field (or whose backfill has not run) would report
		// "unchanged" while still carrying no region at all. So the no-op test
		// is on the stored value, and an empty one always writes.
		from := tenant.GetString("region")
		// Idempotent no-op: already there is success, not an error.
		if from != "" && from == target {
			return e.JSON(http.StatusOK, map[string]any{
				"status": "unchanged",
				"region": target,
				"from":   from,
			})
		}

		// Order matters and is decided by ADR #59 §2.1a: the pointer must never
		// lead the data, and the REASON must be recorded before the pointer
		// moves. With one region the earlier orchestration steps are no-ops;
		// when a second exists, the row migration, the terminal home_region
		// rewrite and the token re-issue all precede this write.
		//
		// The audit row is written first so a crash between the two leaves an
		// event for a move that did not complete — recoverable and visible —
		// rather than a completed move nobody can explain. It is best-effort;
		// see recordRegionChange for why that direction is the safe one.
		recordRegionChange(app, tenant.Id, adminActor(e), from, target, req.Reason)
		tenant.Set("region", target)
		if err := app.Save(tenant); err != nil {
			log.Printf("/admin/tenants/%s/region: save failed: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "region update failed"})
		}

		displayFrom := from
		if displayFrom == "" {
			displayFrom = "(unset)"
		}
		log.Printf("/admin/tenants/%s/region: tenant %s moved %s → %s (reason: %q)",
			tenant.Id, maskEmail(tenant.GetString("email")), displayFrom, target, req.Reason)
		return e.JSON(http.StatusOK, map[string]any{
			"status": "updated",
			"region": target,
			"from":   from,
		})
	}
}

// parseRegionUpdateRequest decodes and validates the set-region
// body and canonicalises the target region, mirroring
// parseTierOverrideRequest: a body carrying an instruction the
// struct cannot see refuses instead of moving anyway. The caller
// has already refused a nil body. When handled is true the
// refusal response has already been written.
func parseRegionUpdateRequest(e *core.RequestEvent) (req regionUpdateRequest, target string, handled bool, err error) {
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
	raw, readErr := io.ReadAll(e.Request.Body)
	if readErr != nil || strings.TrimSpace(string(raw)) == "" {
		return req, "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	// Region and reason are both required, so a body carrying
	// an instruction the struct cannot see must refuse instead
	// of moving anyway: an unknown field (e.g. residency) was
	// ignored while the operator believed it constrained the
	// move, a case-variant "Region" key matched only by
	// encoding/json's case-insensitive fallback, and null
	// region/reason decoded to "" and refused only by accident
	// of the downstream checks. Presence is checked on the raw
	// object because null and absent decode identically into
	// the struct, and unmarshalling the whole body also
	// refuses a second trailing JSON object. Mirrors the admin
	// update-tenant / grant-subscription field refusals in
	// this file.
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return req, "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	if handled, err := validateRegionUpdateFields(e, fields); handled {
		return req, "", true, err
	}
	if dup := duplicateJSONKey(raw); dup != "" {
		return req, "", true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "duplicate field " + dup + " in set-region body",
		})
	}
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&req); err != nil {
		return req, "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}

	// Validate against the closed set up front so an unknown region is bad
	// input (400), not a schema failure surfacing as a 500. The set is
	// closed by ADR #59 §Q2: an unvalidated string must never silently open
	// a second spelling of one region, which would be a routing bug that
	// looks like a data bug.
	target = strings.ToLower(strings.TrimSpace(req.Region))
	if !isKnownRegion(target) {
		return req, "", true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "unknown region — must be one of " + strings.Join(knownRegions(), ", "),
		})
	}
	if strings.TrimSpace(req.Reason) == "" {
		return req, "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": "reason is required (audit trail)"})
	}
	if len([]rune(req.Reason)) > 1024 {
		// tenant_region_events.reason is Max:1024; a longer reason
		// would fail the audit Save (best-effort) while the move
		// still lands — an unaudited residency change.
		return req, "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": "reason must be at most 1024 characters"})
	}
	return req, target, false, nil
}

// validateRegionUpdateFields refuses unknown, null or non-string
// fields in the set-region body, in sorted name order so the
// refusal names a deterministic field. When handled is true the
// refusal response has already been written.
func validateRegionUpdateFields(e *core.RequestEvent, fields map[string]json.RawMessage) (handled bool, err error) {
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		switch name {
		case "region", "reason":
		default:
			return true, e.JSON(http.StatusBadRequest, map[string]any{
				"error": "unknown field " + name + " in set-region body (use region or reason)",
			})
		}
		if string(fields[name]) == "null" {
			return true, e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must not be null"})
		}
		var value string
		if err := json.Unmarshal(fields[name], &value); err != nil {
			return true, e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must be a string"})
		}
	}
	return false, nil
}

// knownRegions returns the closed residency set, in presentation order.
//
// Mirrors RegionCode::ALL in crates/kasirmu-core/src/regional.rs and the
// values list on the tenants.region select. Three spellings of one region is
// the failure this vocabulary exists to prevent, so the set is named once per
// language and the two are kept in step by the migration test.
func knownRegions() []string { return []string{regionGlobal} }

// isKnownRegion reports whether raw is a member of the closed residency set.
// Case-insensitive: region codes are canonicalised to lowercase (RegionCode's
// serde form), so a caller sending "Global" names the same region.
func isKnownRegion(raw string) bool {
	for _, r := range knownRegions() {
		if r == raw {
			return true
		}
	}
	return false
}

// ── POST /api/v1/admin/tenants/{id}/devices/{deviceId}/revoke ─────

// handleAdminRevokeDevice revokes one POS device. Mirrors the tenant's own
// handleWebRevokeDevice semantics (idempotent, 404 covers both "missing"
// and "belongs to someone else" so no existence leaks across tenants) but
// is guarded by adminAuth instead of a tenant session.
func handleAdminRevokeDevice(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenantID := e.Request.PathValue("id")
		deviceID := e.Request.PathValue("deviceId")
		if deviceID == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "device id is required"})
		}
		// Serialize load-check-save on the per-tenant lock, mirroring
		// the tenant's own handleWebRevokeDevice: unlocked, this
		// handler raced that path (both observe "not revoked", the
		// second save overwrites the first revoked_at, breaking the
		// idempotent one-timestamp answer) and grant-subscription's
		// clearTenantDeviceRevocations, which clears revoked_at under
		// this lock — a stale snapshot saved after the clear
		// re-revoked a device the grant had just released. The
		// machine row is loaded under the lock, so the ownership and
		// already-revoked checks below read the fresh row; the 404
		// still covers both "missing" and "belongs to someone else".
		unlock := tenantLocks.lock(tenantID)
		defer unlock()
		machine, err := app.FindRecordById("tenant_machines", deviceID)
		if err != nil || machine.GetString("tenant_id") != tenantID {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "device not found"})
		}
		// Idempotent: already-revoked devices return the existing timestamp
		// (formatDateField — GetString leaks PocketBase's internal form).
		if existing := formatDateField(machine, "revoked_at"); existing != "" {
			return e.JSON(http.StatusOK, map[string]any{"status": "revoked", "revoked_at": existing})
		}
		now := time.Now().UTC().Format(time.RFC3339)
		machine.Set("revoked_at", now)
		if err := app.Save(machine); err != nil {
			log.Printf("/admin/tenants/%s/devices/%s/revoke: save failed: %v", tenantID, deviceID, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "revoke failed"})
		}
		log.Printf("/admin/tenants/%s/devices/%s/revoke: device %q revoked by admin", tenantID, deviceID, machine.GetString("machine_id"))
		return e.JSON(http.StatusOK, map[string]any{"status": "revoked", "revoked_at": now, "machine_id": machine.GetString("machine_id")})
	}
}

// clearTenantDeviceRevocations clears revoked_at on every tenant_machines
// row for a tenant, returning how many were cleared.
//
// Called from the grant-subscription flip so "un-revoke this tenant" releases
// its devices too (ADR #58 §4a Q-C). Without this, the client-side device check
// (§2.4a.2) would keep refusing sessions for an account that is active again.
//
// Best-effort: rows are cleared independently so one bad record cannot leave
// the rest revoked, and the caller logs the partial count. A device that
// should stay revoked is re-revoked with the existing per-device endpoint.
func clearTenantDeviceRevocations(app core.App, tenantID string) (int, error) {
	machines, err := app.FindRecordsByFilter("tenant_machines", "tenant_id = {:tenant_id}", "", 0, 0,
		map[string]any{"tenant_id": tenantID})
	if err != nil {
		return 0, err
	}
	cleared := 0
	var firstErr error
	for _, machine := range machines {
		if formatDateField(machine, "revoked_at") == "" {
			continue
		}
		machine.Set("revoked_at", "")
		if err := app.Save(machine); err != nil {
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		cleared++
	}
	return cleared, firstErr
}

// ── POST /api/v1/admin/tenants/{id}/grant-subscription ────────────

// grantSubscriptionRequest is the body for the manual grant endpoint —
// the path for transfer/e-wallet customers who paid outside Paddle and
// Midtrans. Exactly one of Months/ExpiresAt; Reason is mandatory (audit).
type grantSubscriptionRequest struct {
	TierKey   string `json:"tier_key"`
	Months    int    `json:"months"`
	ExpiresAt string `json:"expires_at"`
	Reason    string `json:"reason"`
}

// handleAdminGrantSubscription creates a fully signed subscription record
// via the same template the payment webhooks use (tierQuotas, grace calc,
// signSubscription), so the POS trusts a manual grant exactly like a paid
// one. Refuses to stack on an active subscription (use renew/tier-override
// instead) and re-activates a revoked/suspended tenant.
func handleAdminGrantSubscription(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}
		if e.Request.Body == nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "JSON body required"})
		}
		var req grantSubscriptionRequest
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
		raw, readErr := io.ReadAll(e.Request.Body)
		if readErr != nil || strings.TrimSpace(string(raw)) == "" {
			// Oversized/unreadable/empty body must not grant the
			// 12-month default term.
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		// tier_key and reason are required and exactly one of
		// months/expires_at constrains the term, with months
		// omitted defaulting to 12. A body carrying an
		// instruction the struct cannot see must refuse instead
		// of granting anyway: a misspelled "month":6 used to
		// grant the 12-month default, an unknown field (e.g.
		// days) was ignored while the operator believed the
		// grant constrained, null months/expires_at decoded to
		// the zero value and granted the default term, and an
		// explicit months:0 or empty expires_at did the same, and
		// duplicate keys silently resolved last-wins (months 1 then
		// 120 granted the 120-month term, tier_key pro then
		// enterprise granted enterprise). Presence is checked on
		// the raw object because null and absent decode
		// identically into the struct, and
		// unmarshalling the whole body also refuses a second
		// trailing JSON object. Mirrors the admin tier-override
		// / renew field refusals.
		var fields map[string]json.RawMessage
		if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		names := make([]string, 0, len(fields))
		for name := range fields {
			names = append(names, name)
		}
		sort.Strings(names)
		for _, name := range names {
			switch name {
			case "tier_key", "months", "expires_at", "reason":
			default:
				return e.JSON(http.StatusBadRequest, map[string]any{
					"error": "unknown field " + name + " in grant-subscription body (use tier_key, months, expires_at or reason)",
				})
			}
			if string(fields[name]) == "null" {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must not be null"})
			}
		}
		if dup := duplicateJSONKey(raw); dup != "" {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": "duplicate field " + dup + " in grant-subscription body",
			})
		}
		dec := json.NewDecoder(strings.NewReader(string(raw)))
		dec.DisallowUnknownFields()
		if err := dec.Decode(&req); err != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		if _, present := fields["months"]; present && req.Months == 0 {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "months must be positive"})
		}
		if _, present := fields["expires_at"]; present && req.ExpiresAt == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be YYYY-MM-DD"})
		}
		if strings.TrimSpace(req.Reason) == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "reason is required (audit trail)"})
		}
		if len([]rune(req.Reason)) > 1024 {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "reason must be at most 1024 characters"})
		}
		if req.Months > 120 {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "months must be at most 120"})
		}
		if _, known := TierPriceUSD[req.TierKey]; !known {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "unknown tier_key"})
		}
		if req.Months < 0 {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "months must be positive"})
		}
		if req.Months > 0 && req.ExpiresAt != "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "use months or expires_at, not both"})
		}

		now := time.Now().UTC()
		var expiresAt time.Time
		if req.ExpiresAt != "" {
			t, err := parseInclusiveDate(req.ExpiresAt)
			if err != nil {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be YYYY-MM-DD"})
			}
			if !t.After(now) {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be in the future"})
			}
			if t.After(now.AddDate(10, 0, 0)) {
				return e.JSON(http.StatusBadRequest, map[string]any{"error": "expires_at must be within 10 years"})
			}
			expiresAt = t
		} else {
			if req.Months == 0 {
				req.Months = 12
			}
			expiresAt = now.AddDate(0, req.Months, 0)
		}

		// Serialize on the per-tenant lock the tenant-facing
		// renew/pause/resume paths and admin activate/revoke/renew/
		// tier-override hold, and re-fetch the tenant row under it:
		// the active-subscription check below, the create, and the
		// tenant status flip are a check-then-act on shared rows.
		// Unlocked, two concurrent grants both passed the check and
		// stacked two active subscriptions, and a concurrent
		// tenant-row write (contact edit, region move, revoke)
		// landing between the fetch above and the flip save was
		// overwritten by the stale snapshot. The fetch above only
		// proves existence for the 404/body-validation order; the
		// row saved below is the one re-fetched here. Mirrors
		// handleAdminRenew (admin_dashboard.go).
		fresh, unlock, handledErr, handled := lockAndRefetchTenant(app, e, tenant.Id)
		if handled {
			return handledErr
		}
		defer unlock()
		tenant = fresh

		// Conflict: stacking a manual grant on an active subscription
		// would shadow it (subscriptionSummary returns the latest record).
		//
		// The lookup error is NOT "no active subscription": proceeding on a
		// failed read would stack a second active subscription and shadow
		// the existing one. Fail closed with a 500 and write nothing.
		subs, subErr := app.FindRecordsByFilter("subscriptions",
			"tenant_id = {:tid}", "-starts_at", 1, 0,
			map[string]any{"tid": tenant.Id})
		if subErr != nil {
			log.Printf("/admin/tenants/%s/grant-subscription: active-subscription lookup failed: %v", tenant.Id, subErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "failed to check for an active subscription"})
		}
		if len(subs) > 0 && subs[0].GetString("status") == "active" {
			return e.JSON(http.StatusConflict, map[string]any{"error": "active subscription exists; use renew or tier-override"})
		}

		// ── Webhook-equivalent provisioning (paddle_webhook.go:942-996) ──
		maxStores, maxPOS, allowedTypes := tierQuotas(req.TierKey, "")
		startsAt := now.Format(time.RFC3339)
		expires := expiresAt.Format(time.RFC3339)
		grace := calculateGraceUntil(req.TierKey, expiresAt).Format(time.RFC3339)
		payload := SubscriptionPayload{
			TenantID:        tenant.Id,
			TierKey:         req.TierKey,
			Status:          "active",
			MaxLocations:    maxStores,
			MaxPOSInstances: maxPOS,
			AllowedTypes:    allowedTypes,
			StartsAt:        startsAt,
			ExpiresAt:       expires,
			GraceUntil:      grace,
			IssuedAt:        startsAt,
		}
		// D2: carry any admin-authored per-feature grants into the signed payload.
		payload.Features = featureGrantsForTenant(app, tenant.Id)
		payloadStr, signature, err := signSubscription(payload)
		if err != nil {
			log.Printf("/admin/tenants/%s/grant-subscription: sign failed: %v", tenant.Id, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "grant failed"})
		}
		subCol, collErr := app.FindCollectionByNameOrId("subscriptions")
		if collErr != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "grant failed"})
		}
		subRecord := core.NewRecord(subCol)
		subRecord.Set("payment_provider", "manual")
		subRecord.Set("bundle_id", "")
		subRecord.Set("tenant_id", []string{tenant.Id})
		subRecord.Set("tier_key", req.TierKey)
		subRecord.Set("status", "active")
		subRecord.Set("starts_at", startsAt)
		subRecord.Set("expires_at", expires)
		subRecord.Set("grace_until", grace)
		// Persist the quota block so /status and later re-signs read
		// current values instead of zero values (mirrors renew.go M5).
		subRecord.Set("max_stores", maxStores)
		subRecord.Set("max_pos_instances", maxPOS)
		if b, err := json.Marshal(allowedTypes); err == nil {
			subRecord.Set("allowed_types", string(b))
		}
		subRecord.Set("signed_payload", payloadStr)
		subRecord.Set("signature", signature)
		if saveErr := app.Save(subRecord); saveErr != nil {
			log.Printf("/admin/tenants/%s/grant-subscription: save failed: %v", tenant.Id, saveErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "grant failed"})
		}
		// A tenant that just paid must not stay revoked/suspended.
		//
		// This flip is deliberate and tested (see admin_lifecycle_test.go,
		// "Revoked tenant flipped to active") — it is NOT the bug ADR #58
		// §2.4a.3 briefly claimed it was. What it must also do, now that the
		// per-device verdict is ENFORCED client-side (§2.4a.2), is clear the
		// device rows: otherwise an active tenant's tills keep refusing
		// sessions, because nothing else clears tenant_machines.revoked_at.
		// ADR #58 §4a Q-C option B.
		if tenant.GetString("status") != "active" {
			tenant.Set("status", "active")
			if saveErr := app.Save(tenant); saveErr != nil {
				log.Printf("/admin/tenants/%s/grant-subscription: tenant status flip failed: %v", tenant.Id, saveErr)
			}
			// Clear per-device revocations so "un-revoke this tenant" means
			// the whole account (ADR #58 §4a Q-C). Best-effort per row: one
			// failing save must not fail the grant, which has already been
			// written above.
			cleared, clearErr := clearTenantDeviceRevocations(app, tenant.Id)
			if clearErr != nil {
				log.Printf("/admin/tenants/%s/grant-subscription: clearing device revocations failed after %d cleared: %v",
					tenant.Id, cleared, clearErr)
			} else if cleared > 0 {
				log.Printf("/admin/tenants/%s/grant-subscription: cleared %d revoked device(s) with the tenant un-revoke",
					tenant.Id, cleared)
			}
		}
		log.Printf("/admin/tenants/%s/grant-subscription: tenant %s → %s until %s (reason: %q)",
			tenant.Id, maskEmail(tenant.GetString("email")), req.TierKey, expires, safePrefix(req.Reason, 200))
		return e.JSON(http.StatusOK, map[string]any{
			"status":     "active",
			"tier_key":   req.TierKey,
			"expires_at": expires,
		})
	}
}

// ── DELETE /api/v1/admin/tenants/{id} ─────────────────────────────

// deleteTenantRequest is the body for the guarded cascade delete.
type deleteTenantRequest struct {
	// Must equal the tenant email (case-insensitive) — a server-side
	// double-key mirroring the UI's confirm-by-email gate.
	ConfirmEmail string `json:"confirm_email"`
	Reason       string `json:"reason"`
}

// tenantErasureCounts tallies every row class the cascade touches, so the
// response and the log line can report counts without naming the tenant.
type tenantErasureCounts struct {
	machines, subscriptions, keysUnlinked           int
	identities, identityEvents                      int
	trialRegistrations, trialClaims, trialEmailLogs int
	enterpriseApprovals, checkoutIntents            int
	regionEvents                                    int
	buildIntegrityReports, buildIntegrityAlerts     int
	revenueEventsAnonymized                         int
	revenueAdjustmentsAnonymized                    int
	trialFraudHashesRetained                        int
}

// erasureCollectionExists reports whether a collection is provisioned. A
// missing collection holds no rows, so there is nothing to erase from it
// (trial_email_log's ensure step only logs a warning at boot, so a
// deployment can legitimately lack it); any other lookup error aborts.
func erasureCollectionExists(app core.App, name string) (bool, error) {
	if _, err := app.FindCollectionByNameOrId(name); err != nil {
		if isNoRowsError(err) {
			return false, nil
		}
		return false, fmt.Errorf("looking up %s collection: %w", name, err)
	}
	return true, nil
}

// deleteErasureRows deletes every row of collection matching filter and
// returns the count. Read and delete errors abort the caller's
// transaction — a failed read must never look like "no rows".
func deleteErasureRows(app core.App, collection, filter string, params map[string]any) (int, error) {
	exists, err := erasureCollectionExists(app, collection)
	if err != nil {
		return 0, err
	}
	if !exists {
		return 0, nil
	}
	rows, err := app.FindRecordsByFilter(collection, filter, "", 0, 0, params)
	if err != nil {
		return 0, fmt.Errorf("reading %s: %w", collection, err)
	}
	for _, row := range rows {
		if err := app.Delete(row); err != nil {
			return 0, fmt.Errorf("deleting %s row %s: %w", collection, row.Id, err)
		}
	}
	return len(rows), nil
}

// purgeTenantMemoryState drops the in-memory state bound to the tenant or
// its email: web sessions, pending OTP codes, one-time exchange codes,
// pairing sessions, the login-lockout entry, and the email/tenant-keyed
// window-limiter entries. It runs only after the database transaction
// commits, so a rolled-back delete leaves logins untouched. The persisted
// lockout row is deleted inside the transaction (see the handler); this
// clears the in-memory mirror. Returns the web sessions dropped.
func purgeTenantMemoryState(tenantID, email string) int {
	sessionsDropped := webOtpStore.deleteSessionsForTenant(tenantID)
	webOtpStore.deleteCode(email)

	webExchangeStore.deleteForTenant(tenantID)

	globalPairingStore.mu.Lock()
	for code, sess := range globalPairingStore.byCode {
		if sess.TenantID == tenantID || normalizeEmail(sess.Email) == email {
			delete(globalPairingStore.byCode, code)
			delete(globalPairingStore.byToken, sess.PollToken)
		}
	}
	globalPairingStore.mu.Unlock()

	loginLockoutTrackerInst.mu.Lock()
	delete(loginLockoutTrackerInst.entries, loginLockoutKey(email))
	loginLockoutTrackerInst.mu.Unlock()

	for _, limiter := range []*windowLimiter{
		otpRequestLimiter, otpVerifyLimiter,
		webLoginLimiter, webRegisterLimiter,
		webResetRequestLimiter, webResetVerifyLimiter,
		recoverLimiter,
	} {
		limiter.mu.Lock()
		delete(limiter.entries, email)
		limiter.mu.Unlock()
	}
	for _, limiter := range []*windowLimiter{webPauseLimiter, webResumeLimiter, apiRotationLimiter, exchangeIssueLimiter} {
		limiter.mu.Lock()
		delete(limiter.entries, tenantID)
		limiter.mu.Unlock()
	}
	return sessionsDropped
}

// handleAdminDeleteTenant erases a tenant and everything attached to it.
//
// Deleted: tenant_machines, subscriptions, tenant_identities,
// identity_events (by tenant, by provider email, and by the subjects the
// identity rows carried — a refusal row may name the email or the subject
// without ever linking a tenant), trial_registrations, trial_claims (by
// tenant or email), trial_email_log rows for the tenant's subscriptions,
// enterprise_approvals issued to the email, midtrans_checkout_intents,
// tenant_region_events, build_integrity_reports,
// build_integrity_alert_state, the persisted login-lockout row, and the
// tenant record itself. In-memory sessions/OTP/exchange/pairing/lockout/
// limiter state is dropped after the transaction commits.
//
// Retained as salted hashes only: trial_fraud_hashes rows (email/device/
// pair HMACs, no readable PII) so erasure cannot reset the trial lock.
// Retained but anonymized, per the retention policy
// (docs/security/data-residency-and-retention.md §4; website privacy §7
// legal-obligation retention): license_keys keep their rows as the
// financial audit trail for real payments, losing the activated_by link
// and any identifying notes; revenue_events and revenue_adjustments keep
// provider/amount/tier for tax and audit, losing the tenant linkage, the
// provider subscription id, and any identifying notes. The Postgres sync
// DB is NOT reachable from this process (no PG driver or credentials);
// its per-tenant purge is the operator procedure in DEPLOY.md
// ("Tenant erasure: Postgres sync-DB purge").
//
// The admin tenant itself is undeletable.
func handleAdminDeleteTenant(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !adminAuth(app, e) {
			return nil
		}
		tenant, err := app.FindRecordById("tenants", e.Request.PathValue("id"))
		if err != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}
		req, handled, reqErr := parseDeleteTenantRequest(e)
		if handled {
			return reqErr
		}

		// Serialize on the per-tenant lock every other admin tenant
		// writer (activate/revoke/renew/tier-override/grant/contact
		// edit/region/revoke-device), the tenant-facing
		// renew/pause/resume paths, and the webhook writers hold, and
		// re-fetch the tenant row under it, holding the lock through
		// the cascade below. Without it, a contact edit landing
		// between fetch and cascade changed the tenant email after
		// the confirm_email check read the stale snapshot — the
		// guard passed for an address the tenant no longer held —
		// and a grant/activate/webhook creating a subscription,
		// machine, or key linkage between the cascade reads left
		// live rows attached to a deleted tenant (cascadeDelete
		// is false), including a paid key still activatable after
		// erasure. The fetch above only proves existence for the
		// 404/body order; confirm_email, the admin-tenant guard,
		// and the cascade all read the row re-fetched here.
		// Mirrors handleAdminUpdateTenant above.
		unlock := tenantLocks.lock(tenant.Id)
		defer unlock()
		fresh, freshErr := app.FindRecordById("tenants", tenant.Id)
		if freshErr != nil {
			return e.JSON(http.StatusNotFound, map[string]any{"error": "tenant not found"})
		}
		tenant = fresh

		if normalizeEmail(req.ConfirmEmail) != tenant.GetString("email") {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "confirm_email must match the tenant email"})
		}
		if isAdminTenantRecord(tenant) {
			return e.JSON(http.StatusForbidden, map[string]any{"error": "the admin tenant cannot be deleted"})
		}
		email := normalizeEmail(tenant.GetString("email"))

		counts, txErr := eraseTenantCascade(app, tenant, email)
		if txErr != nil {
			log.Printf("/admin/tenants/%s (delete): cascade rolled back: %v", tenant.Id, txErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{"error": "delete failed"})
		}
		// In-memory state (the tenant's logins die immediately). Runs only
		// after the transaction committed.
		sessionsDropped := purgeTenantMemoryState(tenant.Id, email)
		// Counts only: the email and the operator's free-text reason are
		// personal data and stay out of the log.
		log.Printf("/admin/tenants/%s (delete): tenant erased by admin — machines=%d subs=%d keys_unlinked=%d identities=%d identity_events=%d trial_registrations=%d trial_claims=%d trial_email_logs=%d enterprise_approvals=%d checkout_intents=%d region_events=%d build_integrity_reports=%d build_integrity_alerts=%d revenue_events_anonymized=%d revenue_adjustments_anonymized=%d trial_fraud_hashes_retained=%d sessions=%d",
			tenant.Id, counts.machines, counts.subscriptions, counts.keysUnlinked,
			counts.identities, counts.identityEvents, counts.trialRegistrations,
			counts.trialClaims, counts.trialEmailLogs, counts.enterpriseApprovals,
			counts.checkoutIntents, counts.regionEvents, counts.buildIntegrityReports,
			counts.buildIntegrityAlerts, counts.revenueEventsAnonymized,
			counts.revenueAdjustmentsAnonymized, counts.trialFraudHashesRetained, sessionsDropped)
		return e.JSON(http.StatusOK, deleteTenantResponse(counts, sessionsDropped))
	}
}

// parseDeleteTenantRequest decodes the delete-tenant body. When
// handled is true the refusal response has already been written
// and err is that write's result. A malformed or empty body is
// not refused here: it falls through to the confirm_email
// mismatch in the handler, as before.
func parseDeleteTenantRequest(e *core.RequestEvent) (req deleteTenantRequest, handled bool, err error) {
	if e.Request.Body == nil {
		return req, false, nil
	}
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
	raw, readErr := io.ReadAll(e.Request.Body)
	if readErr != nil || strings.TrimSpace(string(raw)) == "" {
		return req, false, nil
	}
	// Erasure is irreversible, so the body must say
	// exactly one thing: duplicate keys resolved
	// last-wins (a confirm_email naming another
	// tenant, then this one, satisfied the gate), an
	// unknown field was ignored, and a trailing
	// object was never read. Malformed/empty still
	// falls through to the confirm mismatch below.
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return req, false, nil
	}
	if fieldsHandled, fieldsErr := validateDeleteTenantFields(e, fields, raw); fieldsHandled {
		return req, true, fieldsErr
	}
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	dec.DisallowUnknownFields()
	_ = dec.Decode(&req)
	return req, false, nil
}

// validateDeleteTenantFields refuses unknown and duplicate fields
// in a delete-tenant body, in sorted field order so the refusal
// is deterministic. When handled is true the refusal response
// has already been written.
func validateDeleteTenantFields(e *core.RequestEvent, fields map[string]json.RawMessage, raw []byte) (handled bool, err error) {
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		switch name {
		case "confirm_email", "reason":
		default:
			return true, e.JSON(http.StatusBadRequest, map[string]any{
				"error": "unknown field " + name + " in delete-tenant body (use confirm_email or reason)",
			})
		}
	}
	if dup := duplicateJSONKey(raw); dup != "" {
		return true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "duplicate field " + dup + " in delete-tenant body",
		})
	}
	return false, nil
}

// deleteTenantResponse is the success body for the cascade
// delete: counts only, never the tenant's email or reason.
func deleteTenantResponse(counts tenantErasureCounts, sessionsDropped int) map[string]any {
	return map[string]any{
		"deleted":                        true,
		"machines":                       counts.machines,
		"subscriptions":                  counts.subscriptions,
		"keys_unlinked":                  counts.keysUnlinked,
		"sessions_dropped":               sessionsDropped,
		"identities":                     counts.identities,
		"identity_events":                counts.identityEvents,
		"trial_registrations":            counts.trialRegistrations,
		"trial_claims":                   counts.trialClaims,
		"trial_email_logs":               counts.trialEmailLogs,
		"enterprise_approvals":           counts.enterpriseApprovals,
		"checkout_intents":               counts.checkoutIntents,
		"region_events":                  counts.regionEvents,
		"build_integrity_reports":        counts.buildIntegrityReports,
		"build_integrity_alerts":         counts.buildIntegrityAlerts,
		"revenue_events_anonymized":      counts.revenueEventsAnonymized,
		"revenue_adjustments_anonymized": counts.revenueAdjustmentsAnonymized,
		"trial_fraud_hashes_retained":    counts.trialFraudHashesRetained,
	}
}

// eraseTenantCascade runs the whole erasure cascade in ONE
// transaction, and every read and write error aborts it. Before
// this, three FindRecordsByFilter errors were discarded and
// per-row Delete/Save failures were counted past, so a failed
// read looked like "this tenant has no
// devices/subscriptions/keys": those rows were left attached to
// a deleted tenant (the schema sets cascadeDelete:false on all
// three), and the response still said deleted. Rolling the
// transaction back leaves the tenant and its rows consistent,
// and the operator can retry.
func eraseTenantCascade(app core.App, tenant *core.Record, email string) (tenantErasureCounts, error) {
	var counts tenantErasureCounts
	err := app.RunInTransaction(func(txApp core.App) error {
		return eraseTenantInTx(txApp, tenant, email, &counts)
	})
	return counts, err
}

// eraseTenantInTx is the cascade body, in dependency order:
// identities and their events, subscriptions (capturing provider
// ids), trial-fraud retention, the remaining collections, license
// keys, revenue anonymization, the lockout row, and finally the
// tenant record itself.
func eraseTenantInTx(txApp core.App, tenant *core.Record, email string, counts *tenantErasureCounts) error {
	byTenant := map[string]any{"tid": tenant.Id}
	byTenantOrEmail := map[string]any{"tid": tenant.Id, "email": email}

	if err := eraseTenantIdentities(txApp, tenant.Id, email, byTenant, counts); err != nil {
		return err
	}
	providerIDs, err := eraseTenantSubscriptions(txApp, byTenant, counts)
	if err != nil {
		return err
	}
	if err := retainTenantTrialFraudHashes(txApp, email, byTenant, byTenantOrEmail, counts); err != nil {
		return err
	}
	if err := deleteTenantCollections(txApp, email, byTenant, byTenantOrEmail, counts); err != nil {
		return err
	}
	if err := unlinkTenantLicenseKeys(txApp, tenant.Id, providerIDs, counts); err != nil {
		return err
	}
	if err := anonymizeTenantRevenue(txApp, tenant.Id, email, byTenant, counts); err != nil {
		return err
	}
	if err := deleteTenantLockoutRow(txApp, email); err != nil {
		return err
	}
	// The tenant record itself, last: every required reference to
	// it has been deleted or anonymized above.
	if err := txApp.Delete(tenant); err != nil {
		return fmt.Errorf("deleting tenant: %w", err)
	}
	return nil
}

// eraseTenantIdentities deletes the tenant's identity rows, the
// identity events naming the tenant, the provider email, or any
// captured subject, and identity links naming the erased email
// at the provider.
func eraseTenantIdentities(txApp core.App, tenantID, email string, byTenant map[string]any, counts *tenantErasureCounts) error {
	// Identity subjects first: identity_events rows can name the
	// subject (or the provider email) without a tenant link, so the
	// subjects must be captured before the identity rows go.
	identitySubjects, err := deleteTenantIdentityRows(txApp, byTenant, counts)
	if err != nil {
		return err
	}
	eventFilter := "tenant = {:tid} || email_at_provider = {:email}"
	eventParams := map[string]any{"tid": tenantID, "email": email}
	for i, pair := range identitySubjects {
		eventFilter += fmt.Sprintf(" || (provider = {:p%d} && subject = {:s%d})", i, i)
		eventParams[fmt.Sprintf("p%d", i)] = pair[0]
		eventParams[fmt.Sprintf("s%d", i)] = pair[1]
	}
	if counts.identityEvents, err = deleteErasureRows(txApp, identityEventCollection, eventFilter, eventParams); err != nil {
		return err
	}
	// Identity links naming the erased email at the provider
	// but never linked to this tenant (or linked elsewhere)
	// are still the erased person's identity rows.
	n, err := deleteErasureRows(txApp, identityCollection,
		"email_at_provider = {:email}", map[string]any{"email": email})
	if err != nil {
		return err
	}
	counts.identities += n
	return nil
}

// deleteTenantIdentityRows deletes the identity rows linked to
// the tenant and returns their (provider, subject) pairs.
func deleteTenantIdentityRows(txApp core.App, byTenant map[string]any, counts *tenantErasureCounts) ([][2]string, error) {
	var identitySubjects [][2]string
	exists, err := erasureCollectionExists(txApp, identityCollection)
	if err != nil {
		return nil, err
	}
	if !exists {
		return identitySubjects, nil
	}
	identities, err := txApp.FindRecordsByFilter(identityCollection, "tenant = {:tid}", "", 0, 0, byTenant)
	if err != nil {
		return nil, fmt.Errorf("reading %s: %w", identityCollection, err)
	}
	for _, identity := range identities {
		identitySubjects = append(identitySubjects,
			[2]string{identity.GetString("provider"), identity.GetString("subject")})
		if err := txApp.Delete(identity); err != nil {
			return nil, fmt.Errorf("deleting %s row %s: %w", identityCollection, identity.Id, err)
		}
		counts.identities++
	}
	return identitySubjects, nil
}

// eraseTenantSubscriptions deletes the tenant's subscriptions
// and their trial-email log rows, returning the provider ids the
// subscriptions carried.
func eraseTenantSubscriptions(txApp core.App, byTenant map[string]any, counts *tenantErasureCounts) ([]string, error) {
	// Subscriptions before their trial-email log rows (the log keys
	// on the subscription id as plain text, so the ids are captured
	// before the rows go). Signed payloads die with the tenant.
	subs, err := txApp.FindRecordsByFilter("subscriptions", "tenant_id = {:tid}", "", 0, 0, byTenant)
	if err != nil {
		return nil, fmt.Errorf("reading subscriptions: %w", err)
	}
	providerIDs := collectSubscriptionProviderIDs(subs)
	for _, sub := range subs {
		n, err := deleteErasureRows(txApp, "trial_email_log", "subscription = {:sid}",
			map[string]any{"sid": sub.Id})
		if err != nil {
			return nil, err
		}
		counts.trialEmailLogs += n
		if err := txApp.Delete(sub); err != nil {
			return nil, fmt.Errorf("deleting subscription %s: %w", sub.Id, err)
		}
		counts.subscriptions++
	}
	return providerIDs, nil
}

// collectSubscriptionProviderIDs captures the provider linkage
// of the doomed subscriptions, before deletion: license keys
// minted by a webhook carry paddle/midtrans ids but may never
// have been activated, so activated_by alone misses them and an
// unused paid key would survive erasure still activatable.
func collectSubscriptionProviderIDs(subs []*core.Record) []string {
	var providerIDs []string
	for _, sub := range subs {
		for _, f := range []string{"paddle_sub_id", "midtrans_sub_id", "midtrans_order_id"} {
			if v := sub.GetString(f); v != "" {
				providerIDs = append(providerIDs, v)
			}
		}
	}
	return providerIDs
}

// retainTenantTrialFraudHashes captures the claimed device
// fingerprints and retains salted email/device/pair hashes
// BEFORE the trial rows are deleted, so erasure cannot reset
// the trial lock (owner ruling 2026-12-26). No readable PII is
// retained (trial_fraud.go).
func retainTenantTrialFraudHashes(txApp core.App, email string, byTenant, byTenantOrEmail map[string]any, counts *tenantErasureCounts) error {
	trialDevices, err := collectTrialDevices(txApp, byTenant, byTenantOrEmail)
	if err != nil {
		return err
	}
	counts.trialFraudHashesRetained, err = retainTrialFraudHashes(txApp, email, trialDevices)
	return err
}

// collectTrialDevices reads the device fingerprints from the
// tenant's trial registrations and trial claims, in that order.
func collectTrialDevices(txApp core.App, byTenant, byTenantOrEmail map[string]any) ([]string, error) {
	var trialDevices []string
	registered, err := collectTrialDeviceField(txApp, "trial_registrations",
		"tenant_id = {:tid}", byTenant, "hardware_fingerprint")
	if err != nil {
		return nil, err
	}
	trialDevices = append(trialDevices, registered...)
	claimed, err := collectTrialDeviceField(txApp, "trial_claims",
		"tenant_id = {:tid} || email = {:email}", byTenantOrEmail, "device_id")
	if err != nil {
		return nil, err
	}
	return append(trialDevices, claimed...), nil
}

// collectTrialDeviceField reads one device field from every row
// of a trial collection matching filter. A missing collection
// holds no rows; a failed read aborts.
func collectTrialDeviceField(txApp core.App, collection, filter string, params map[string]any, field string) ([]string, error) {
	exists, err := erasureCollectionExists(txApp, collection)
	if err != nil {
		return nil, err
	}
	if !exists {
		return nil, nil
	}
	rows, err := txApp.FindRecordsByFilter(collection, filter, "", 0, 0, params)
	if err != nil {
		return nil, fmt.Errorf("reading %s: %w", collection, err)
	}
	devices := make([]string, 0, len(rows))
	for _, row := range rows {
		devices = append(devices, row.GetString(field))
	}
	return devices, nil
}

// deleteTenantCollections deletes every remaining
// tenant/email-referencing collection row.
func deleteTenantCollections(txApp core.App, email string, byTenant, byTenantOrEmail map[string]any, counts *tenantErasureCounts) error {
	for _, step := range []struct {
		collection, filter string
		params             map[string]any
		count              *int
	}{
		{"tenant_machines", "tenant_id = {:tid}", byTenant, &counts.machines},
		{"trial_registrations", "tenant_id = {:tid}", byTenant, &counts.trialRegistrations},
		{"trial_claims", "tenant_id = {:tid} || email = {:email}", byTenantOrEmail, &counts.trialClaims},
		{"enterprise_approvals", "email = {:email}", map[string]any{"email": email}, &counts.enterpriseApprovals},
		{midtransCheckoutIntentCollection, "tenant_id = {:tid}", byTenant, &counts.checkoutIntents},
		{tenantRegionEventsCollection, "tenant_id = {:tid}", byTenant, &counts.regionEvents},
		{buildIntegrityCollection, "tenant_id = {:tid}", byTenant, &counts.buildIntegrityReports},
		{buildIntegrityAlertStateCollection, "tenant_id = {:tid}", byTenant, &counts.buildIntegrityAlerts},
	} {
		n, err := deleteErasureRows(txApp, step.collection, step.filter, step.params)
		if err != nil {
			return err
		}
		*step.count = n
	}
	return nil
}

// unlinkTenantLicenseKeys revokes and unlinks the tenant's
// license keys, keeping the rows: minted keys are the financial
// audit trail for real payments. But a kept row must not stay a
// live bearer <redacted> or a linkage record: revoke it (status
// + revoked_at, so the public CRL carries its hash), clear
// provider ids, and drop notes wholesale (CRL publishes notes
// as the revocation reason, and free text can name the person
// without naming the email/tenant id). Provider-linked unused
// keys are found via the captured subscription provider ids.
func unlinkTenantLicenseKeys(txApp core.App, tenantID string, providerIDs []string, counts *tenantErasureCounts) error {
	keyFilter := "activated_by = {:tid}"
	keyParams := map[string]any{"tid": tenantID}
	for i, pid := range providerIDs {
		keyFilter += fmt.Sprintf(" || paddle_sub_id = {:p%d} || midtrans_sub_id = {:p%d} || midtrans_order_id = {:p%d}", i, i, i)
		keyParams[fmt.Sprintf("p%d", i)] = pid
	}
	keys, err := txApp.FindRecordsByFilter("license_keys", keyFilter, "", 0, 0, keyParams)
	if err != nil {
		return fmt.Errorf("reading license_keys: %w", err)
	}
	for _, k := range keys {
		k.Set("activated_by", "")
		k.Set("status", "revoked")
		if formatDateField(k, "revoked_at") == "" {
			k.Set("revoked_at", time.Now().UTC().Format(time.RFC3339))
		}
		k.Set("paddle_sub_id", "")
		k.Set("midtrans_sub_id", "")
		k.Set("midtrans_order_id", "")
		k.Set("notes", "")
		if err := txApp.Save(k); err != nil {
			return fmt.Errorf("unlinking license key %s: %w", k.Id, err)
		}
		counts.keysUnlinked++
	}
	return nil
}

// anonymizeTenantRevenue anonymizes the retained revenue rows:
// events first, then adjustments.
func anonymizeTenantRevenue(txApp core.App, tenantID, email string, byTenant map[string]any, counts *tenantErasureCounts) error {
	if err := anonymizeRevenueEvents(txApp, tenantID, email, byTenant, counts); err != nil {
		return err
	}
	return anonymizeRevenueAdjustments(txApp, byTenant, counts)
}

// anonymizeRevenueEvents retains revenue events for tax/audit,
// anonymized. The tenant_id relation is Required, so clearing it
// through txApp.Save would fail validation; the raw UPDATE
// inside the same transaction is the anonymization, and it must
// land before the tenant delete or PocketBase's
// required-reference guard refuses the delete outright.
func anonymizeRevenueEvents(txApp core.App, tenantID, email string, byTenant map[string]any, counts *tenantErasureCounts) error {
	exists, err := erasureCollectionExists(txApp, "revenue_events")
	if err != nil {
		return err
	}
	if !exists {
		return nil
	}
	events, err := txApp.FindRecordsByFilter("revenue_events", "tenant_id = {:tid}", "", 0, 0, byTenant)
	if err != nil {
		return fmt.Errorf("reading revenue_events: %w", err)
	}
	if len(events) > 0 {
		if _, err := txApp.DB().NewQuery(
			`UPDATE revenue_events
             SET tenant_id = '', subscription_id = '', notes = ''
             WHERE tenant_id = {:tid}`,
		).Bind(map[string]any{"tid": tenantID, "email": email}).Execute(); err != nil {
			return fmt.Errorf("anonymizing revenue_events: %w", err)
		}
	}
	counts.revenueEventsAnonymized = len(events)
	return nil
}

// anonymizeRevenueAdjustments applies the same retention to
// revenue adjustments, but tenant_id is optional there, so the
// ordinary Save path clears it.
func anonymizeRevenueAdjustments(txApp core.App, byTenant map[string]any, counts *tenantErasureCounts) error {
	exists, err := erasureCollectionExists(txApp, "revenue_adjustments")
	if err != nil {
		return err
	}
	if !exists {
		return nil
	}
	adjustments, err := txApp.FindRecordsByFilter("revenue_adjustments", "tenant_id = {:tid}", "", 0, 0, byTenant)
	if err != nil {
		return fmt.Errorf("reading revenue_adjustments: %w", err)
	}
	for _, adj := range adjustments {
		adj.Set("tenant_id", "")
		adj.Set("notes", "")
		if err := txApp.Save(adj); err != nil {
			return fmt.Errorf("anonymizing revenue adjustment %s: %w", adj.Id, err)
		}
		counts.revenueAdjustmentsAnonymized++
	}
	return nil
}

// deleteTenantLockoutRow deletes the persisted login-lockout
// row for the email (raw table created by login_lockout.go, not
// a collection; absent until the tracker attaches, hence the
// existence probe).
func deleteTenantLockoutRow(txApp core.App, email string) error {
	lockoutRows, err := txApp.DB().NewQuery(
		`SELECT COUNT(*) FROM sqlite_master
         WHERE type = 'table' AND name = 'rate_limit_login_lockouts'`,
	).Rows()
	if err != nil {
		return fmt.Errorf("probing login-lockout table: %w", err)
	}
	lockoutTable := 0
	if lockoutRows.Next() {
		if err := lockoutRows.Scan(&lockoutTable); err != nil {
			_ = lockoutRows.Close()
			return fmt.Errorf("probing login-lockout table: %w", err)
		}
	}
	if err := lockoutRows.Close(); err != nil {
		return fmt.Errorf("probing login-lockout table: %w", err)
	}
	if lockoutTable > 0 {
		if _, err := txApp.DB().NewQuery(
			`DELETE FROM rate_limit_login_lockouts WHERE key = {:key}`,
		).Bind(map[string]any{"key": loginLockoutKey(email)}).Execute(); err != nil {
			return fmt.Errorf("deleting login-lockout row: %w", err)
		}
	}
	return nil
}

// ── Tenant health (saas-3 support box) ────────────────────────────

// summaryStatus extracts the status string from a dashboard summary map
// (licenseSummary / subscriptionSummary), or "none" when the tenant has
// no such record. Same "none" vocabulary the account page fallback uses.
func summaryStatus(v any) string {
	if m, ok := v.(map[string]any); ok {
		if s, ok := m["status"].(string); ok && s != "" {
			return s
		}
	}
	return "none"
}

// tenantHealth aggregates the four per-tenant signals the admin hub can
// see TODAY into one row for the support tenant-health view (owner go
// D95; R5 dossier: nothing previously joined these per tenant):
// license status, subscription verdict, device last-seen, and the
// deployed app version.
//
// HONESTY RULE (brief hard rule): the hub only learns app_version from
// trial_registrations — trial claims are the ONLY device→hub report
// that carries it (pb_schema.json app_version lives solely there). A
// tenant without a trial registration reports version "unknown": never
// fabricated from the server build, the subscription tier, or another
// tenant's row. Closing that gap (a real device→hub version report on
// /status) is a named follow-up — this slice adds NO new reporting
// protocol and aggregates ONLY stored data.
func tenantHealth(app core.App, rec *core.Record) map[string]any {
	health := map[string]any{
		"tenantStatus":       rec.GetString("status"),
		"licenseStatus":      summaryStatus(licenseSummary(app, rec.Id)),
		"subscriptionStatus": summaryStatus(subscriptionSummary(app, rec.Id)),
	}

	// Devices: total + revoked count + the most recent last-seen (the
	// sync pulse the hub already stores on every machine row).
	machines, err := app.FindRecordsByFilter("tenant_machines",
		"tenant_id = {:tid}", "-created", 0, 0,
		map[string]any{"tid": rec.Id})
	devicesTotal, devicesRevoked := 0, 0
	lastSeen := ""
	if err == nil {
		for _, m := range machines {
			devicesTotal++
			if formatDateField(m, "revoked_at") != "" {
				devicesRevoked++
			}
			if ls := formatDateField(m, "last_seen_at"); ls != "" && (lastSeen == "" || ls > lastSeen) {
				lastSeen = ls
			}
		}
	}
	health["devices"] = devicesTotal
	health["devicesRevoked"] = devicesRevoked
	health["lastSeenAt"] = lastSeen

	// Deployed version: only where a trial registration reported it.
	// Absence is "unknown" — the newest claim wins if several exist.
	// Sorted by first_seen_at: trial_registrations carries NO created
	// autodate field, and an invalid sort silently yields zero rows.
	version := "unknown"
	if trials, err := app.FindRecordsByFilter("trial_registrations",
		"tenant_id = {:tid}", "-first_seen_at", 1, 0,
		map[string]any{"tid": rec.Id}); err == nil && len(trials) > 0 {
		if v := trials[0].GetString("app_version"); v != "" {
			version = v
		}
	}
	health["appVersion"] = version
	return health
}
