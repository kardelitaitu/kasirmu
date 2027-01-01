package main

import (
	"crypto/rand"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net/http"
	"sort"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/pocketbase/pocketbase/core"
)

// GenerateCodeRequest is the JSON body for POST /api/v1/admin/enterprise-codes.
type GenerateCodeRequest struct {
	// Prospect email (optional but recommended for tracking).
	Email string `json:"email"`
	// Prospect or company name (optional).
	ProspectName string `json:"prospect_name"`
	// Optional custom code — if empty, a random code is generated.
	CustomCode string `json:"custom_code"`
}

// GenerateCodeResponse is the JSON response from the code generation endpoint.
type GenerateCodeResponse struct {
	Code         string `json:"code"`
	Email        string `json:"email,omitempty"`
	ProspectName string `json:"prospect_name,omitempty"`
	Status       string `json:"status"`
	CreatedAt    string `json:"created_at"`
}

// handleGenerateEnterpriseCode returns an HTTP handler for creating enterprise
// trial approval codes (admin-only).
//
// Requires Authorization: Bearer <admin_key> (OZ_ADMIN_KEY) or a web session
// belonging to the admin tenant (OZ_ADMIN_EMAIL) — the same gate as the
// admin dashboard endpoints. LSE-9 fix: this previously accepted ANY valid
// tenant api_key, letting any activated customer mint approval codes.
//
// POST /api/v1/admin/enterprise-codes
func handleGenerateEnterpriseCode(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// ── Authenticate ──────────────────────────────────────
		if !authenticateAdmin(app, e) {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "Authorization: Bearer <admin_key> header required",
			})
		}

		code, email, prospect, handled, err := parseGenerateCodeRequest(e)
		if handled {
			return err
		}

		// Check for uniqueness. A missing row is `sql.ErrNoRows`; any OTHER
		// lookup error (unreadable collection, bad field) must not be read
		// as "code is free" — that would mint a duplicate that only the
		// unique index catches later, or a duplicate at all if the index is
		// ever dropped. Only not-found continues.
		existing, lookupErr := app.FindFirstRecordByData("enterprise_approvals", "code", code)
		if lookupErr != nil && !errors.Is(lookupErr, sql.ErrNoRows) {
			log.Printf("enterprise-admin: code uniqueness lookup failed: %v", lookupErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to check code uniqueness",
			})
		}
		if existing != nil {
			return e.JSON(http.StatusConflict, map[string]any{
				"error": "code already exists",
			})
		}

		// ── Create the approval code record ────────────────────
		coll, collErr := app.FindCollectionByNameOrId("enterprise_approvals")
		if collErr != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "server misconfiguration: enterprise_approvals collection not found",
			})
		}
		rec := core.NewRecord(coll)
		rec.Set("code", code)
		rec.Set("email", email)
		rec.Set("prospect_name", prospect)
		rec.Set("status", "unused")
		// B43: the schema has created_by for attribution; the handler
		// never filled it, so every privileged code was minted
		// anonymously. Record which admin credential created it.
		who := adminIdentity(app, e)
		rec.Set("created_by", who)

		if saveErr := app.Save(rec); saveErr != nil {
			log.Printf("enterprise-admin: failed to save approval code: %v", saveErr)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to create approval code",
			})
		}

		log.Printf("enterprise-admin: generated approval code %s for %s (by %s)", maskLicenseKey(code),
			maskEmail(email), maskAdminWho(who))

		return e.JSON(http.StatusOK, GenerateCodeResponse{
			Code:         code,
			Email:        email,
			ProspectName: prospect,
			Status:       "unused",
			CreatedAt:    time.Now().UTC().Format(time.RFC3339),
		})
	}
}

// parseGenerateCodeRequest decodes and validates the enterprise
// code request. When handled is true the refusal response has
// already been written and err is that write's result.
func parseGenerateCodeRequest(e *core.RequestEvent) (code, email, prospect string, handled bool, err error) {
	// ── Parse request body ─────────────────────────────────
	var req GenerateCodeRequest
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, adminMaxBodyBytes)
	raw, readErr := io.ReadAll(e.Request.Body)
	if readErr != nil {
		// Oversized/unreadable JSON must not silently mint a
		// code the operator never described.
		return "", "", "", true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "invalid JSON body",
		})
	}
	if strings.TrimSpace(string(raw)) != "" {
		decoded, bodyHandled, bodyErr := decodeGenerateCodeBody(e, raw)
		if bodyHandled {
			return "", "", "", true, bodyErr
		}
		req = decoded
	}

	// ── Generate or validate code ──────────────────────────
	code = strings.ToUpper(strings.TrimSpace(req.CustomCode))
	if code == "" {
		code = generateApprovalCode()
	}
	if msg := validateCustomCode(code); msg != "" {
		return "", "", "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": msg})
	}
	email = strings.ToLower(strings.TrimSpace(req.Email))
	prospect = strings.TrimSpace(req.ProspectName)
	if msg := validateCodeContact(email, prospect); msg != "" {
		return "", "", "", true, e.JSON(http.StatusBadRequest, map[string]any{"error": msg})
	}

	return code, email, prospect, false, nil
}

// decodeGenerateCodeBody decodes a non-empty enterprise code body.
// When handled is true the refusal response has already been
// written and err is that write's result.
func decodeGenerateCodeBody(e *core.RequestEvent, raw []byte) (req GenerateCodeRequest, handled bool, err error) {
	// An empty body, {} or an explicit empty custom_code is
	// the deliberate all-optional shape: mint a random code.
	// A body carrying an instruction the struct cannot see
	// must refuse instead of decoding to the zero value and
	// minting anyway: a misspelled custom_code used to mint
	// a random code instead of the agreed one, a null or
	// whitespace-only email/prospect_name dropped the
	// tracking attribution, an unknown field (e.g. days)
	// was ignored while the operator believed the code
	// constrained, and a null body minted a random code.
	// Each code is a bearer <redacted> for a 30-day
	// Enterprise trial, so an unintended mint is a live
	// entitlement. Presence is checked on the raw object
	// because null and absent decode identically.
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil || fields == nil {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	if fieldsHandled, fieldsErr := validateGenerateCodeFields(e, fields, raw); fieldsHandled {
		return req, true, fieldsErr
	}
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&req); err != nil {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
	}
	if msg := blankGenerateCodeField(req); msg != "" {
		return req, true, e.JSON(http.StatusBadRequest, map[string]any{"error": msg})
	}
	return req, false, nil
}

// validateGenerateCodeFields refuses unknown, null and duplicate
// fields in an enterprise code body, in sorted field order so the
// refusal is deterministic. When handled is true the refusal
// response has already been written.
func validateGenerateCodeFields(e *core.RequestEvent, fields map[string]json.RawMessage, raw []byte) (handled bool, err error) {
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		switch name {
		case "email", "prospect_name", "custom_code":
		default:
			return true, e.JSON(http.StatusBadRequest, map[string]any{
				"error": "unknown field " + name + " in enterprise code body (use email, prospect_name or custom_code)",
			})
		}
		if string(fields[name]) == "null" {
			return true, e.JSON(http.StatusBadRequest, map[string]any{"error": name + " must not be null"})
		}
	}
	if dup := duplicateJSONKey(raw); dup != "" {
		return true, e.JSON(http.StatusBadRequest, map[string]any{
			"error": "duplicate field " + dup + " in enterprise code body",
		})
	}
	return false, nil
}

// blankGenerateCodeField returns the refusal message for the
// first whitespace-only (but non-empty) field, or "" when none.
func blankGenerateCodeField(req GenerateCodeRequest) string {
	for _, field := range []struct{ name, value string }{
		{"email", req.Email},
		{"prospect_name", req.ProspectName},
		{"custom_code", req.CustomCode},
	} {
		if field.value != "" && strings.TrimSpace(field.value) == "" {
			return field.name + " must not be blank"
		}
	}
	return ""
}

// validateCustomCode checks a custom approval code's length and
// alphabet, returning the refusal message or "" when valid.
func validateCustomCode(code string) string {
	if len(code) < 8 {
		return "custom_code must be at least 8 characters"
	}

	// B42: mirror the schema's field caps (ensureEnterpriseApprovals:
	// code Max:64, email Max:254, prospect_name Max:256). PocketBase
	// validates by RUNE count ("casted to []rune to count multi-byte
	// chars as one"), so the pre-check must too — otherwise oversized
	// input sails past the handler and fails at Save, surfacing a 500
	// for plainly bad client data (same class as B30's unknown
	// tier_key).
	if utf8.RuneCountInString(code) > 64 {
		return "custom_code must be at most 64 characters"
	}
	// Custom codes are bearer-shaped and logged (masked): keep them
	// to the generated alphabet so a code cannot carry CR/LF or
	// other log-forging / URL-breaking characters.
	for _, c := range code {
		if !(c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '-') {
			return "custom_code must contain only A-Z, 0-9 and '-'"
		}
	}
	return ""
}

// validateCodeContact checks the optional email/prospect fields
// against the schema caps, returning the refusal message or "".
func validateCodeContact(email, prospect string) string {
	if email != "" && !isValidEmail(email) {
		return "email is not a valid address"
	}
	if utf8.RuneCountInString(email) > 254 {
		return "email must be at most 254 characters"
	}
	if strings.ContainsFunc(prospect, unicode.IsControl) {
		return "prospect_name must not contain control characters"
	}
	if utf8.RuneCountInString(prospect) > 256 {
		return "prospect_name must be at most 256 characters"
	}
	return ""
}

// handleListEnterpriseCodes returns a list of all enterprise approval codes
// (admin-only). Supports filtering by status via query parameter.
//
// GET /api/v1/admin/enterprise-codes?status=unused
func handleListEnterpriseCodes(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// ── Authenticate ──────────────────────────────────────
		if !authenticateAdmin(app, e) {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "Authorization: Bearer <admin_key> header required",
			})
		}

		// ── List codes (optionally filtered by status) ─────────
		statusFilter := e.Request.URL.Query().Get("status")
		filter := ""
		var params map[string]any
		if statusFilter != "" {
			filter = "status = {:status}"
			params = map[string]any{"status": statusFilter}
		}
		records, err := app.FindRecordsByFilter("enterprise_approvals",
			filter, "-created", 100, 0, params)
		if err != nil {
			// Deployments whose collection was created by the boot ensure
			// step (rather than imported from pb_schema.json) have no
			// created autodate field, so the sort itself is invalid and
			// this endpoint answered 500 for every list. Retry unsorted:
			// the codes are still listable, only newest-first ordering is
			// unavailable. A failure of the retry is a real read failure.
			log.Printf("enterprise-admin: sorted list failed (%v), retrying unsorted", err)
			records, err = app.FindRecordsByFilter("enterprise_approvals",
				filter, "", 100, 0, params)
		}
		if err != nil {
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to list approval codes",
			})
		}

		type codeEntry struct {
			Code         string `json:"code"`
			Email        string `json:"email,omitempty"`
			ProspectName string `json:"prospect_name,omitempty"`
			Status       string `json:"status"`
			CreatedAt    string `json:"created_at"`
		}
		entries := make([]codeEntry, 0, len(records))
		for _, r := range records {
			entries = append(entries, codeEntry{
				Code:         r.GetString("code"),
				Email:        r.GetString("email"),
				ProspectName: r.GetString("prospect_name"),
				Status:       r.GetString("status"),
				CreatedAt:    r.GetDateTime("created").Time().UTC().Format(time.RFC3339),
			})
		}

		return e.JSON(http.StatusOK, map[string]any{
			"codes": entries,
			"total": len(entries),
		})
	}
}

// generateApprovalCode creates a random alphanumeric code in the format
// ENT-XXXXXXXX (8 hex chars after the prefix). The prefix makes enterprise
// codes visually distinguishable from license keys.
//
// LSE-19: a crypto/rand failure is fatal (same policy as generateAPIKey) —
// ignoring the error would deterministically mint ENT-00000000 on a broken
// entropy source.
func generateApprovalCode() string {
	b := make([]byte, 4)
	if _, err := rand.Read(b); err != nil {
		log.Fatalf("crypto/rand.Read failed: %v — cannot generate secure approval code", err)
	}
	return "ENT-" + strings.ToUpper(hex.EncodeToString(b))
}

// adminIdentity labels WHICH admin credential authorized the current
// request, for audit fields like enterprise_approvals.created_by (B43).
// It mirrors authenticateAdmin's two accepted forms (addon_admin.go)
// without re-deciding authorization — callers must already have passed
// that gate, so "unknown" only labels an unexpected shape.
func adminIdentity(app core.App, e *core.RequestEvent) string {
	if adminKeyOK(e) {
		return "admin_key"
	}
	token, err := extractBearerToken(e)
	if err != nil {
		return "unknown"
	}
	tenantID := webOtpStore.getSession(hashWebToken(token))
	if tenantID == "" {
		return "unknown"
	}
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		return "unknown"
	}
	return tenant.GetString("email")
}

// maskAdminWho masks an admin identity for logging: the shared-key and
// unknown labels are safe constants, an email identity is masked.
func maskAdminWho(who string) string {
	if strings.Contains(who, "@") {
		return maskEmail(who)
	}
	return who
}
