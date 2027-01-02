package main

// Desktop device link (ADR #54 §2.5).
//
// The wizard's "link this device to my account" step: the POS opens the system browser
// at Google, Google returns to the licence server, and the server binds the identity to
// the tenant the DEVICE proves it holds. The device never sees a Google token, the
// client secret never leaves the server, and the loopback listener receives only a
// single-use code — never a credential.
//
// PKCE runs app → server → Google: the app generates the verifier and sends it here over
// TLS at /start; the server derives the S256 challenge for the consent URL and keeps the
// verifier until the token exchange. Sending the verifier rather than the challenge is
// what lets the exchange happen server-side while the secret stays out of the app.
//
// Endpoints:
//
//	POST /api/v1/desktop/link/google/start    — device-authenticated; returns the consent URL
//	GET  /api/v1/desktop/link/google/callback — Google's return; binds, then hands off to loopback
//	POST /api/v1/desktop/link/consume         — loopback code in, linked account out

import (
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"log"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

const (
	// linkStateTTL bounds how long a started link may be completed.
	linkStateTTL = 10 * time.Minute
	// linkCodeTTL bounds the loopback handoff: the listener is waiting right now, so a
	// code that outlives a human's patience serves nothing.
	linkCodeTTL = 2 * time.Minute
	// Ceilings for the two stores (see pendingStore).
	linkMaxPending = 5000
	linkMaxCodes   = 5000
	// linkPath is the callback Google returns to (the licence host, not the app).
	linkPath = "/api/v1/desktop/link/google/callback"
)

// desktopLinkPending is one started device link, keyed by its state value.
type desktopLinkPending struct {
	tenantID    string // proven by the device's api_key, never taken from the body
	machineID   string
	verifier    string // PKCE verifier; sent only to the token endpoint
	redirectURI string // validated loopback, e.g. http://127.0.0.1:49152
	expiresAt   time.Time
}

// expires satisfies pendingEntry.
func (p *desktopLinkPending) expires() time.Time { return p.expiresAt }

// desktopLinkCode is the one-time handoff to the loopback listener.
type desktopLinkCode struct {
	tenantID  string
	machineID string
	subject   string
	email     string
	expiresAt time.Time
}

// expires satisfies pendingEntry.
func (c *desktopLinkCode) expires() time.Time { return c.expiresAt }

var (
	desktopLinkState = newPendingStore[*desktopLinkPending](linkMaxPending)
	desktopLinkCodes = newPendingStore[*desktopLinkCode](linkMaxCodes)
)

// loopbackRedirect reports whether a redirect_uri has the shape the ADR permits: plain
// http on a loopback address with an explicit port.
//
// Load-bearing: the value comes from the app and the callback redirects to it verbatim,
// so anything else would make this endpoint an open redirect that hands a one-time code
// to whoever asked.
func loopbackRedirect(redirectURI string) bool {
	u, err := url.Parse(redirectURI)
	if err != nil {
		return false
	}
	if u.Scheme != "http" {
		return false
	}
	host := u.Hostname()
	if host != "127.0.0.1" && host != "::1" {
		return false
	}
	// The callback concatenates "?link_code=...&state=..." onto this
	// value, so a query or fragment already present would swallow the
	// one-time code where the listener never parses it; userinfo has no
	// business on a loopback handoff; and the port must be one a
	// browser will actually dial.
	if u.User != nil || u.RawQuery != "" || u.Fragment != "" {
		return false
	}
	port, err := strconv.Atoi(u.Port())
	return err == nil && port >= 1 && port <= 65535
}

// pkceChallenge derives the S256 challenge for a verifier, matching newOAuthState.
func pkceChallenge(verifier string) string {
	sum := sha256.Sum256([]byte(verifier))
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

// generateLinkCode mints the single-use handoff value (48 hex, like the F1 code).
func generateLinkCode() (string, error) {
	b := make([]byte, 24)
	if _, err := randRead(b); err != nil {
		return "", fmt.Errorf("could not generate a link code: %w", err)
	}
	return hex.EncodeToString(b), nil
}

// desktopLinkCallbackURI is the callback Google must have registered for this host.
func desktopLinkCallbackURI(e *core.RequestEvent) string {
	// The override names the WEB callback; this flow's callback shares
	// its origin. Only the validated shape (env_url.go) is honoured —
	// an arbitrary env-named origin would receive the Google code.
	if v, ok := validatedGoogleRedirectURI(os.Getenv("OZ_GOOGLE_REDIRECT_URI")); ok {
		return strings.TrimSuffix(v, googleWebCallbackPath) + linkPath
	}
	return "https://" + e.Request.Host + linkPath
}

// foldedMachineID folds a claimed machine identity to the spelling
// its seat is stored under: activate canonicalizes machine_id (trim +
// lowercase, canonicalMachineID) and /status folds before lookup, so
// no stored seat can carry an uppercase or padded id and folding
// cannot merge two seats. Fold only, no shape rejection -- a garbled
// id still misses the lookup and refuses, exactly as /status treats
// it. Every link door must judge this spelling, or the same device
// respelling its own id reads as a different, unregistered machine.
func foldedMachineID(machineID string) string {
	return strings.ToLower(strings.TrimSpace(machineID))
}

// authenticateDevice resolves the tenant from the device's own api_key and confirms the
// machine is registered to it. Both facts come from the device.
func authenticateDevice(app core.App, e *core.RequestEvent, machineID string) (*core.Record, bool) {
	machineID = foldedMachineID(machineID)
	if machineID == "" {
		e.JSON(http.StatusBadRequest, map[string]any{"error": "machine_id is required"})
		return nil, false
	}
	token, err := extractBearerToken(e)
	if err != nil {
		e.JSON(http.StatusUnauthorized, map[string]any{"error": "missing device credentials"})
		return nil, false
	}
	tenant, err := findTenantByAPIKey(app, token)
	if err != nil || tenant == nil {
		e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid device credentials"})
		return nil, false
	}
	machines, err := app.FindRecordsByFilter("tenant_machines",
		"machine_id = {:mid} && tenant_id = {:tid}", "", 1, 0,
		map[string]any{"mid": machineID, "tid": tenant.Id})
	if err != nil {
		log.Printf("/desktop/link: machine lookup failed: %v", err)
		e.JSON(http.StatusInternalServerError, map[string]any{"error": "could not verify this device"})
		return nil, false
	}
	if len(machines) == 0 {
		// Not registered to this tenant: the wizard runs after activation, so either the
		// device was never activated or the credentials belong to another account.
		e.JSON(http.StatusForbidden, map[string]any{"error": "this device is not registered to that account"})
		return nil, false
	}
	return tenant, true
}

// ── POST /api/v1/desktop/link/google/start ─────────────────────────

// desktopLinkStartRequest is the /start body: the device identity plus the
// PKCE/state/loopback triple the consent round-trip carries.
type desktopLinkStartRequest struct {
	MachineID     string `json:"machine_id"`
	CodeVerifier  string `json:"code_verifier"`
	State         string `json:"state"`
	RedirectURI   string `json:"redirect_uri"`
	PreActivation bool   `json:"pre_activation"`
}

// resolveDesktopLinkStartTenant names the tenant a /start belongs to: a
// pre-activation caller may name one with a bearer api_key (checked again
// at the callback when it names none), every other caller proves the
// device. proceed=false means the refusal response is already sent.
func resolveDesktopLinkStartTenant(app core.App, e *core.RequestEvent, req desktopLinkStartRequest) (*core.Record, string, bool, error) {
	if req.PreActivation {
		if strings.TrimSpace(req.MachineID) == "" {
			return nil, "", false, e.JSON(http.StatusBadRequest, map[string]any{"error": "machine_id is required"})
		}
		if token, err := extractBearerToken(e); err == nil && token != "" {
			if tenant, err := findTenantByAPIKey(app, token); err == nil && tenant != nil {
				return tenant, tenant.Id, true, nil
			}
		}
		return nil, "", true, nil
	}
	tenant, ok := authenticateDevice(app, e, req.MachineID)
	if !ok {
		return nil, "", false, nil // response already sent
	}
	return tenant, tenant.Id, true, nil
}

// desktopLinkStartRequestError is the first shape refusal for a /start
// body, or "" when the loopback/state/verifier triple is well-formed.
func desktopLinkStartRequestError(req desktopLinkStartRequest) string {
	switch {
	case !loopbackRedirect(req.RedirectURI):
		return "redirect_uri must be a loopback http URL with an explicit port"
	case !validOpaqueToken(req.State):
		return "state must be 16-64 characters of [A-Za-z0-9_-]"
	case len(req.CodeVerifier) < 43 || len(req.CodeVerifier) > 128:
		return "code_verifier must be 43-128 characters"
	}
	return ""
}

// handleDesktopLinkStart records a pending link and answers with the consent URL.
func handleDesktopLinkStart(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		clientID := strings.TrimSpace(os.Getenv("OZ_GOOGLE_CLIENT_ID"))
		if clientID == "" {
			return e.JSON(http.StatusServiceUnavailable, map[string]any{"error": "google sign-in is not configured"})
		}

		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, webMaxBodyBytes)
		var req desktopLinkStartRequest
		if !decodeStrictJSONBody(e.Request.Body, &req, "machine_id", "code_verifier", "state", "redirect_uri", "pre_activation") {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		req.MachineID = foldedMachineID(req.MachineID)
		tenant, tenantID, proceed, err := resolveDesktopLinkStartTenant(app, e, req)
		if err != nil || !proceed {
			return err // response already sent when proceed is false
		}
		// The link ends in a sync-terminal credential, so it is a
		// credential-issuing door like the emailed-code link and
		// pairing claim: a non-active account is refused at the start
		// door too, before any pending flow is minted. A pre-activation
		// caller that named no tenant is checked at the callback, once
		// the identity names the account.
		if tenant != nil && tenant.GetString("status") != "active" {
			return e.JSON(http.StatusForbidden, map[string]any{"error": "this account is not active"})
		}
		if msg := desktopLinkStartRequestError(req); msg != "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": msg})
		}
		if !desktopLinkState.put(req.State, &desktopLinkPending{
			tenantID:    tenantID,
			machineID:   req.MachineID,
			verifier:    req.CodeVerifier,
			redirectURI: req.RedirectURI,
			expiresAt:   time.Now().Add(linkStateTTL),
		}) {
			return e.JSON(http.StatusServiceUnavailable, map[string]any{
				"error": "too many links in progress, try again shortly",
			})
		}
		return e.JSON(http.StatusOK, map[string]any{
			"authorizeUrl": oauthAuthorizeURL(clientID, desktopLinkCallbackURI(e), req.State, pkceChallenge(req.CodeVerifier)),
		})
	}
}

// ── GET /api/v1/desktop/link/google/callback ───────────────────────

// handleDesktopLinkCallback completes the link and hands the app a one-time code.
//
// Google reaches this without a session, which is why the state carries the tenant: the
// pending record — minted only for a device that authenticated — is the authority.
func handleDesktopLinkCallback(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		clientID := strings.TrimSpace(os.Getenv("OZ_GOOGLE_CLIENT_ID"))
		clientSecret := strings.TrimSpace(os.Getenv("OZ_GOOGLE_CLIENT_SECRET"))
		if clientID == "" || clientSecret == "" {
			return e.JSON(http.StatusServiceUnavailable, map[string]any{"error": "google sign-in is not configured"})
		}
		query := e.Request.URL.Query()
		state := query.Get("state")
		if state == "" || query.Get("code") == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "missing state or code"})
		}
		pending, ok := desktopLinkState.take(state)
		if !ok {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid or expired link state"})
		}

		token, err := exchangeOAuthCode(googleTokenEndpoint, clientID, clientSecret,
			desktopLinkCallbackURI(e), query.Get("code"), pending.verifier)
		if err != nil {
			log.Printf("/desktop/link/google/callback: token exchange failed: %v", err)
			return linkErrorRedirect(e, pending.redirectURI, "exchange_failed", state)
		}
		claims, err := validateIDToken(token.IDToken, clientID, time.Now())
		if err != nil {
			log.Printf("/desktop/link/google/callback: id_token rejected: %v", err)
			return linkErrorRedirect(e, pending.redirectURI, "invalid_token", state)
		}

		// A non-active account must not complete the link (see the start
		// door): checked before resolveIdentity so a suspended tenant
		// gains no identity link, machine registration, or loopback
		// code. The state is already spent, so a reactivated account
		// simply restarts the flow.
		if refused, err := identityAccountNotActive(app, pending.tenantID, claims); err != nil {
			log.Printf("/desktop/link/google/callback: status check failed: %v", err)
			return linkErrorRedirect(e, pending.redirectURI, "server_error", state)
		} else if refused {
			return linkErrorRedirect(e, pending.redirectURI, "account_not_active", state)
		}

		// The device proved the tenant; the user proves the identity. resolveIdentity refuses
		// an identity that is not this tenant's own account.
		tenant, outcome, err := resolveIdentity(app, providerGoogle, claims.Subject,
			claims.Email, claims.EmailVerified, pending.tenantID)
		if err != nil {
			log.Printf("/desktop/link/google/callback: resolve failed: %v", err)
			return linkErrorRedirect(e, pending.redirectURI, "server_error", state)
		}
		switch outcome {
		case IdentityBound, IdentityLinked, IdentityCreated:
			log.Printf("/desktop/link/google: %s identity on tenant %s (%s)", providerGoogle, tenant.Id, outcome)
		case IdentityConflict, IdentityRefusedMismatch, IdentityRefusedReserved, IdentityRefusedUnverified:
			return linkErrorRedirect(e, pending.redirectURI, string(outcome), state)
		default:
			log.Printf("/desktop/link/google/callback: unexpected outcome %q", outcome)
			return linkErrorRedirect(e, pending.redirectURI, "server_error", state)
		}

		// Belt to the pre-resolve check: an account suspended between
		// that check and resolution still earns no machine or code;
		// consume re-checks before any credential is issued.
		if tenant.GetString("status") != "active" {
			return linkErrorRedirect(e, pending.redirectURI, "account_not_active", state)
		}
		if _, err := registerMachine(app, pending.machineID, tenant.Id, false); err != nil {
			log.Printf("/desktop/link/google: registerMachine warning for %s: %v", pending.machineID, err)
		}

		code, err := generateLinkCode()
		if err != nil {
			log.Printf("/desktop/link/google/callback: %v", err)
			return linkErrorRedirect(e, pending.redirectURI, "server_error", state)
		}
		if !desktopLinkCodes.put(code, &desktopLinkCode{
			tenantID:  tenant.Id,
			machineID: pending.machineID,
			subject:   claims.Subject,
			email:     claims.Email,
			expiresAt: time.Now().Add(linkCodeTTL),
		}) {
			return linkErrorRedirect(e, pending.redirectURI, "busy", state)
		}
		// Echo the flow state: the loopback listener accepts only a callback
		// carrying it, so a local process that finds the ephemeral port
		// cannot inject a foreign code or error into the wait.
		return e.Redirect(http.StatusFound, pending.redirectURI+"?link_code="+url.QueryEscape(code)+
			"&state="+url.QueryEscape(state))
	}
}

// identityAccountNotActive reports whether the account this callback
// would resolve to is not active, mirroring the tenant resolveIdentity
// would land
// on: the device-proven tenant when the flow claimed one, else the
// tenant already bound to the Google subject, else — for a verified,
// non-reserved address — the tenant owning that email. A flow that
// would create a fresh account names no existing tenant and is not
// refused here; creation mints an active tenant.
func identityAccountNotActive(app core.App, claimedTenantID string, claims *oauthIDClaims) (bool, error) {
	tenantID := claimedTenantID
	if tenantID == "" {
		if existing, err := findIdentity(app, providerGoogle, claims.Subject); err != nil {
			return false, err
		} else if existing != nil {
			tenantID = existing.GetString("tenant")
		} else if claims.EmailVerified && !reservedAdminEmails()[normalizeEmail(claims.Email)] {
			tenant, err := app.FindFirstRecordByData("tenants", "email", normalizeEmail(claims.Email))
			if errors.Is(err, sql.ErrNoRows) || (err == nil && tenant == nil) {
				return false, nil // no account yet; resolveIdentity creates one
			}
			if err != nil {
				return false, err // a failed read cannot prove no account exists
			}
			return tenant.GetString("status") != "active", nil
		} else {
			return false, nil // resolveIdentity refuses reserved/unverified itself
		}
	}
	tenant, err := app.FindRecordById("tenants", tenantID)
	if err != nil {
		return false, err
	}
	return tenant.GetString("status") != "active", nil
}

// linkErrorRedirect sends the app back to its own listener with a reason it can show,
// rather than leaving the browser on a JSON error nobody is looking at.
func linkErrorRedirect(e *core.RequestEvent, redirectURI, reason, state string) error {
	// State rides along on refusals too: the listener refuses a callback
	// without it, genuine failure included.
	return e.Redirect(http.StatusFound, redirectURI+"?link_error="+url.QueryEscape(reason)+
		"&state="+url.QueryEscape(state))
}

// ── POST /api/v1/desktop/link/consume ──────────────────────────────

// handleDesktopLinkConsume exchanges the loopback code for the linked account.
//
// The code is single-use AND bound to the machine that started the flow, so a code
// lifted out of the loopback URL is worthless on another device.
func handleDesktopLinkConsume(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, webMaxBodyBytes)
		var req struct {
			LinkCode      string `json:"link_code"`
			MachineID     string `json:"machine_id"`
			PreActivation bool   `json:"pre_activation"`
		}
		if !decodeStrictJSONBody(e.Request.Body, &req, "link_code", "machine_id", "pre_activation") {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid JSON body"})
		}
		req.MachineID = foldedMachineID(req.MachineID)
		var tenant *core.Record
		if !req.PreActivation {
			var ok bool
			tenant, ok = authenticateDevice(app, e, req.MachineID)
			if !ok {
				return nil
			}
		} else if strings.TrimSpace(req.MachineID) == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "machine_id is required"})
		}
		// Consume issues the sync-terminal credential, so a non-active
		// account is refused here even if it was suspended inside the
		// code TTL — exactly as the emailed-code consume and pairing
		// claim refuse. Checked before the code is taken, so a
		// reactivated account can still spend it inside its TTL; the
		// pre-activation branch peeks to name the code's tenant first.
		if tenant != nil && tenant.GetString("status") != "active" {
			return e.JSON(http.StatusForbidden, map[string]any{"error": "this account is not active"})
		}
		peeked, ok := desktopLinkCodes.peek(req.LinkCode)
		if !ok {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid or expired link code"})
		}
		if tenant == nil {
			codeTenant, err := app.FindRecordById("tenants", peeked.tenantID)
			if err != nil || codeTenant.GetString("status") != "active" {
				return e.JSON(http.StatusForbidden, map[string]any{"error": "this account is not active"})
			}
		}
		code, ok := desktopLinkCodes.take(req.LinkCode)
		if !ok {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid or expired link code"})
		}
		if (tenant != nil && code.tenantID != tenant.Id) || code.machineID != req.MachineID {
			// Same answer as an unknown code: a mismatch is either a replay from elsewhere or a
			// device that did not start this flow. Note the code is ALREADY burned by take()
			// above — deliberate, like a one-time password: the cost of a leaked code is a
			// wasted two-minute window, not a link, and the legitimate device simply retries.
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "invalid or expired link code"})
		}
		// The device is linked; the sync credential is what lets it sync as a registered
		// terminal (ADR #54 §2.5 step 6). Best-effort: see sync_terminals.go.
		return e.JSON(http.StatusOK, map[string]any{
			"tenantId": code.tenantID,
			"provider": providerGoogle,
			"email":    code.email,
			"terminal": terminalPayloadForLink(code.machineID, code.tenantID),
		})
	}
}
