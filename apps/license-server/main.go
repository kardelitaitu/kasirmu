// Package main is the entry point for the kasir.mu license server.
// It extends PocketBase with custom Go hooks for license activation,
// renewal, and status checks with RSA-2048 signing.
//
// Windows manifest: the committed rsrc_windows_amd64.syso embeds
// app.manifest (asInvoker, numeric RT_MANIFEST type 24) into the Windows
// build so UAC never raises an elevation consent prompt. Regenerate it with:
//
//	go generate ./...          (runs: go-winres make --arch amd64)
//
// The .syso is committed so `go build` on Windows needs no extra tooling.
//
//go:generate go run github.com/tc-hib/go-winres@v0.3.3 make --arch amd64
package main

import (
	"crypto"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/x509"
	_ "embed"
	"encoding/base64"
	"encoding/pem"
	"errors"
	"fmt"
	"log"
	"net/http"
	"os"
	"strings"
	"unicode"
	"unicode/utf8"

	"github.com/pocketbase/pocketbase"
	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tools/types"
)

// pbSchemaJSON is the PocketBase collections schema embedded at build time.
// A fresh deployment (empty pb_data volume) boots with only the default
// system collections; the business collections (license_keys, tenants,
// subscriptions, tenant_machines) are imported idempotently on first boot
// from this file so the server never starts "healthy" with activation
// endpoints failing with "collections not found".
//
//go:embed pb_schema.json
var pbSchemaJSON []byte

// requiredCollections are the business collections the license API depends
// on. If any is missing at serve time, the embedded pb_schema.json is
// imported (see ensureCollections).
var requiredCollections = []string{
	"license_keys",
	"tenants",
	"subscriptions",
	"tenant_machines",
	"trial_registrations",
	"trial_claims",
	"trial_email_log",
	"revenue_events",
	"revenue_adjustments",
}

// privateKey is the RSA-2048 private key loaded from the
// OZ_LICENSE_PRIVATE_KEY environment variable at startup.
var privateKey *rsa.PrivateKey

// clientIPObs is the process-wide bounded observer that logs the raw
// X-Forwarded-For chain + resolved client IP for the first
// clientIPObserveCap distinct IPs. It is a package-level singleton so every
// request shares one capped seen-set and counter (see helpers.go).
var clientIPObs = newClientIPObserver()

func main() {
	app := pocketbase.New()
	if err := configureLicenseApp(app, os.Getenv("OZ_LICENSE_PRIVATE_KEY")); err != nil {
		log.Fatal(err)
	}
	if err := app.Start(); err != nil {
		log.Fatal(err)
	}
}

// configureLicenseApp is everything main does before Start: load the RSA
// signing key, run the fail-fast env gates, and bind the OnServe hook.
// Split out so a refused key or a refused gate is a testable error and
// the binding itself is pinned, instead of only a bad deploy reaching
// the log.Fatal wrappers. The order is the contract: no gate runs with
// an unloaded key, and the serve handler is bound only once every gate
// has passed, so a refused boot can never serve.
func configureLicenseApp(app core.App, keyPEM string) error {
	key, err := parseLicensePrivateKey(keyPEM)
	if err != nil {
		return err
	}
	privateKey = key
	log.Println("RSA private key loaded successfully")
	if err := verifyBootConfig(); err != nil {
		return err
	}
	app.OnServe().BindFunc(licenseServeHandler(app))
	return nil
}

// parseLicensePrivateKey decodes the OZ_LICENSE_PRIVATE_KEY env value into
// the RSA signing key. It is split out of main so every refusal — missing
// env, undecodable PEM, unparseable DER, and a well-formed non-RSA key —
// is a testable error instead of a log.Fatal only a bad deploy can reach.
// normalizePEM repairs the usual env-var mangling (single line, literal
// backslash-n, surrounding quotes) before decoding; both PKCS#1 and
// PKCS#8 encodings are accepted because modern tooling emits the latter.
func parseLicensePrivateKey(keyPEM string) (*rsa.PrivateKey, error) {
	if keyPEM == "" {
		return nil, errors.New("OZ_LICENSE_PRIVATE_KEY environment variable is required")
	}

	block, _ := pem.Decode([]byte(normalizePEM(keyPEM)))
	if block == nil {
		return nil, fmt.Errorf("failed to decode PEM block from OZ_LICENSE_PRIVATE_KEY (key length: %d bytes, starts with: %q)",
			len(keyPEM), safePrefix(keyPEM, 40))
	}

	key, err := x509.ParsePKCS1PrivateKey(block.Bytes)
	if err == nil {
		return key, nil
	}
	// Try PKCS8 format (more common with modern tools)
	pkcs8Key, err2 := x509.ParsePKCS8PrivateKey(block.Bytes)
	if err2 != nil {
		return nil, fmt.Errorf("failed to parse RSA private key (PKCS1: %v, PKCS8: %v)", err, err2)
	}
	rsaKey, ok := pkcs8Key.(*rsa.PrivateKey)
	if !ok {
		return nil, errors.New("key is not an RSA private key")
	}
	return rsaKey, nil
}

// verifyBootConfig runs every fail-fast env gate before serving, in a
// fixed order, returning the first refusal. Each gate exists because the
// alternative is a server that boots "healthy" while a surface silently
// fails on every request: SMTP sender identity (signup codes/receipts),
// Paddle and Midtrans webhook config (purchases provisioning nothing
// while the provider retries forever), web-session TTL, admin-key
// strength, and client-IP trust posture. Split out of main so a dropped
// or reordered gate is a failing test, not a production surprise.
func verifyBootConfig() error {
	for _, verify := range []func() error{
		verifySMTPConfig,
		verifyPaddleConfig,
		verifyMidtransConfig,
		verifyWebSessionConfig,
		verifyAdminKeyConfig,
		verifyClientIPConfig,
	} {
		if err := verify(); err != nil {
			return err
		}
	}
	return nil
}

// licenseServeHandler is the OnServe hook: HTTP hardening and router
// middleware, the idempotent boot migrations, route registration, the
// daily schedulers, the generic-API lock sweep, and the root redirect,
// in that order. Split out of main so a test can boot the exact handler
// production binds — fresh-volume provisioning, route mounting, and the
// fail-closed path when a migration refuses — instead of a hand-mirrored
// copy of the route table that can drift from it.
func licenseServeHandler(app core.App) func(se *core.ServeEvent) error {
	return func(se *core.ServeEvent) error {
		// Tighten PocketBase's file-transfer HTTP defaults (header/idle
		// windows, header cap) for this small-JSON API; see
		// server_hardening.go. Must run before se.Next() starts serving.
		hardenLicenseHTTPServer(se.Server)
		// Router-level /api/v1 body cap: backstop for handlers that decode
		// without their own MaxBytesReader (server_hardening.go).
		se.Router.BindFunc(func(e *core.RequestEvent) error {
			applyLicenseBodyCap(e)
			return e.Next()
		})
		// Rate-limit keying fix (H2 confirmed defect): every limiter keys on
		// e.RealIP(), and RealIP() only trusts X-Forwarded-For once
		// Settings.TrustedProxy.Headers is seeded. Without it the Caddy
		// reverse_proxy peer (localhost:8080) collapsed every client onto the
		// loopback address, so all clients worldwide shared ONE budget.
		//
		// Seed the trusted-proxy setting and register a router-level middleware
		// that collapses the XFF chain to the single real client IP BEFORE any
		// route handler runs — so RealIP() (and therefore every limiter) sees the
		// client, not 127.0.0.1. UseLeftmostIP stays false: because the
		// middleware already reduces XFF to exactly ONE value, leftmost/rightmost
		// is irrelevant.
		hops := resolveTrustedHops()
		if err := seedClientIPSettings(app); err != nil {
			log.Printf("[client-ip] failed to seed TrustedProxy settings: %v", err)
		} else {
			log.Printf("[client-ip] TrustedProxy seeded: X-Forwarded-For trusted, %d hop(s) from edge", hops)
		}
		se.Router.BindFunc(func(e *core.RequestEvent) error {
			// Capture the RAW inbound forwarded chain BEFORE the collapse below,
			// so the bounded observer can report what the edge actually sent.
			rawXFF := e.Request.Header.Get("X-Forwarded-For")
			remoteIP := stripPort(e.Request.RemoteAddr)
			clientIP := normalizeClientIP(e.Request.Header, remoteIP, hops)
			// Collapse to exactly one value so RealIP() re-parses a single clean
			// entry regardless of leftmost/rightmost policy.
			e.Request.Header.Set("X-Forwarded-For", clientIP)
			// Bounded observability: log the raw chain + remote + resolved IP for
			// the first clientIPObserveCap distinct resolved IPs only, so we learn
			// in production whether the edges append or replace X-Forwarded-For
			// without probing the rate-limited service. No-op after the cap and
			// never per-request (guarded by the mutex/counter in helpers.go).
			clientIPObs.LogResolveInfo(rawXFF, remoteIP, clientIP)
			clientIPObs.LogResolveMatchesRemote(rawXFF, remoteIP, clientIP)
			return e.Next()
		})

		// Boot migrations, in dependency order (see bootMigrations).
		// Fail closed: the first refusal aborts boot before any route
		// mounts, so the server never answers against a half-migrated
		// volume.
		if err := runBootMigrations(bootMigrations(app)); err != nil {
			return err
		}
		// Admin identity precondition (admin registration squat guard):
		// createTenant now refuses self-signup for the admin email on
		// every registration path, so the admin tenants row is a hard
		// precondition that must be provisioned out of band. Warn — but
		// never fail boot — when it is missing or not email_verified:
		// without this the fail-closed outcome would be invisible.
		warnAdminTenantState(app)
		// Wire rate-limiter persistence to SQLite (H2 audit). Idempotent
		// and logs-and-returns on schema/hydrate failure so the server can
		// still boot in degraded in-memory-only mode if SQLite is unavailable.
		// Runs BEFORE route registration — once routes are mounted, /activate
		// and /renew requests immediately call allow()/recordFailure() which
		// need the persistence handle.
		ipRateLimiter.attachPersistence(app)
		keyFailTracker.attachPersistence(app)
		// Escalating brute-force login lockout (H2 audit restart survival)
		registerLoginLockoutPersistence(app)

		se.Router.POST("/api/v1/license/activate", handleActivate(app))
		// LSE-11 phase A: emails a recovery code (inbox proof) that lets a
		// re-activating caller rotate the tenant api_key. Requires the same
		// email + license-key proof as activation; see license_recover.go.
		se.Router.POST("/api/v1/license/recover", handleLicenseRecover(app))
		se.Router.POST("/api/v1/license/renew", handleRenew(app))
		// Hardware-fingerprint trial lock (SPEC-2026-TRIAL-LOCK): claims a
		// device's one trial; answers 403 TRIAL_ALREADY_CLAIMED on reuse.
		se.Router.POST(trialPath, handleTrial(app))
		// /status uses POST + Authorization: Bearer <api_key> to keep the
		// credential out of URLs (which would otherwise leak it to webserver
		// access logs, CDN logs, browser history, and Referer headers).
		se.Router.POST("/api/v1/license/status", handleStatus(app))
		// Origin attestation (ADR #55): unauthenticated by design -- the client has
		// no credential until it has attested the host it is about to use.
		se.Router.POST("/api/v1/license/attest", handleAttest(app))
		// Certificate/Licence Revocation List (ADR #58 §2.1/§2.2): public,
		// cryptographically signed list of revoked keys and tenants.
		se.Router.GET("/api/v1/license/crl", handleLicenseCrl(app))
		// C3.3: Pause/resume subscription endpoints
		se.Router.POST("/api/v1/license/pause", handlePause(app))
		se.Router.POST("/api/v1/license/resume", handleResume(app))
		// C4.2: Enterprise self-serve trial (gated by approval code)
		se.Router.POST("/api/v1/license/enterprise-trial", handleEnterpriseTrial(app))
		// C4.2: Admin endpoints for enterprise approval code management
		se.Router.POST("/api/v1/admin/enterprise-codes", handleGenerateEnterpriseCode(app))
		se.Router.GET("/api/v1/admin/enterprise-codes", handleListEnterpriseCodes(app))
		// C4.3: Add-on marketplace admin endpoints
		se.Router.POST("/api/v1/admin/license-addons", handleAddLicenseAddon(app))
		se.Router.DELETE("/api/v1/admin/license-addons", handleRemoveLicenseAddon(app))
		se.Router.GET("/api/v1/admin/license-addons", handleListLicenseAddons(app))
		// Public website support form → Discord channel (see contact.go).
		se.Router.POST("/api/v1/web/contact", handleContact(app))
		// Website tenant-email OTP auth + account dashboard (see web_otp.go).
		// request-otp / verify-otp are the login flow; /me reads the session;
		// logout invalidates it. All four enforce the CORS allowlist from
		// OZ_WEB_ALLOWED_ORIGINS and per-email/IP rate limits in-handler.
		se.Router.POST("/api/v1/web/request-otp", handleRequestOTP(app))
		se.Router.POST("/api/v1/web/verify-otp", handleVerifyOTP(app))
		// Password login + set-password (see web_password.go). login is the
		// email+password alternative to request-otp; set-password is
		// session-authenticated (the account sets its own password from the
		// dashboard). Both enforce the same CORS allowlist.
		se.Router.POST("/api/v1/web/login", handleLoginPassword(app))
		se.Router.POST("/api/v1/web/set-password", handleSetPassword(app))
		// Signup + forgot-password (see web_password.go). register pairs
		// email+password and emails a confirmation code (verify-otp
		// completes it); request-password-reset / reset-password implement
		// the OTP-proved password reset with a 7-day cooldown. All enforce
		// the same CORS allowlist + per-email/IP rate limits.
		se.Router.POST("/api/v1/web/register", handleRegister(app))
		se.Router.POST("/api/v1/web/request-password-reset", handleRequestPasswordReset(app))
		se.Router.POST("/api/v1/web/reset-password", handleResetPassword(app))
		se.Router.GET("/api/v1/web/me", handleMe(app))
		se.Router.GET("/api/v1/web/session", handleWebSession(app))
		se.Router.POST("/api/v1/web/logout", handleLogout(app))
		// One-time session exchange (hardening F1) — lets the login flow hand
		// a session to the Worker without the token ever appearing in a URL.
		se.Router.POST("/api/v1/web/exchange-issue", handleExchangeIssue(app))
		se.Router.POST("/api/v1/web/exchange-consume", handleExchangeConsume(app))
		// Google sign-in (ADR #54): start redirects to the consent screen, callback
		// completes the flow and hands the Worker a one-time code.
		se.Router.GET("/api/v1/web/oauth/google/start", handleWebOAuthGoogleStart(app))
		se.Router.GET("/api/v1/web/oauth/google/callback", handleWebOAuthGoogleCallback(app))
		// Desktop device link (ADR #54 §2.5).
		se.Router.POST("/api/v1/desktop/link/google/start", handleDesktopLinkStart(app))
		se.Router.GET("/api/v1/desktop/link/google/callback", handleDesktopLinkCallback(app))
		se.Router.POST("/api/v1/desktop/link/consume", handleDesktopLinkConsume(app))
		// The emailed-code alternative (ADR #54 §2.6): no browser, so the tablet can use it.
		se.Router.POST("/api/v1/desktop/link/email/request", handleDesktopLinkEmailRequest(app))
		se.Router.POST("/api/v1/desktop/link/email/consume", handleDesktopLinkEmailConsume(app))
		// Tablet device-code pairing (ADR #56 §2.5 / §5 Q1).
		se.Router.POST("/api/v1/pairing/start", handlePairingStart(app))
		se.Router.POST("/api/v1/pairing/claim", handlePairingClaim(app))
		se.Router.POST("/api/v1/pairing/poll", handlePairingPoll(app))
		// User dashboard (ADR #42 Phase 2) — session-authed read endpoints.
		se.Router.GET("/api/v1/web/usage", handleWebUsage(app))
		se.Router.GET("/api/v1/web/devices", handleWebDevices(app))
		// Linked sign-in methods (ADR #54).
		se.Router.GET("/api/v1/web/identities", handleWebIdentities(app))
		se.Router.DELETE("/api/v1/web/identities/{id}", handleWebUnlinkIdentity(app))
		se.Router.POST("/api/v1/web/devices/{id}/revoke", handleWebRevokeDevice(app))
		// Web-session subscription resume — the account-portal counterpart
		// of /api/v1/license/resume (see resume.go). Tenant from session only.
		se.Router.POST("/api/v1/web/subscription/resume", handleWebResumeSubscription(app))
		se.Router.POST("/api/v1/web/subscription/pause", handleWebPauseSubscription(app))
		// Admin dashboard (ADR #42 Phase 3) — OZ_ADMIN_KEY gated.
		se.Router.GET("/api/v1/admin/tenants", handleAdminListTenants(app))
		se.Router.GET("/api/v1/admin/tenants/{id}", handleAdminGetTenant(app))
		se.Router.PATCH("/api/v1/admin/tenants/{id}", handleAdminUpdateTenant(app))
		se.Router.POST("/api/v1/admin/tenants/{id}/region", handleAdminSetRegion(app))
		// ADR #57 §Q-B: the release-channel pin store's read and write routes.
		// Admin-authored only — §Q-A makes an attacker who can append to the pin
		// set the failure this control exists to prevent.
		se.Router.GET("/api/v1/admin/release-channels/{channel}/pins", handleAdminGetReleasePins(app))
		se.Router.POST("/api/v1/admin/release-channels/{channel}/pins", handleAdminSetReleasePins(app))
		se.Router.POST("/api/v1/admin/tenants/{id}/activate", handleAdminActivate(app))
		se.Router.POST("/api/v1/admin/tenants/{id}/renew", handleAdminRenew(app))
		se.Router.POST("/api/v1/admin/tenants/{id}/revoke", handleAdminRevoke(app))
		se.Router.POST("/api/v1/admin/tenants/{id}/tier-override", handleAdminTierOverride(app))
		se.Router.POST("/api/v1/admin/tenants/{id}/grant-subscription", handleAdminGrantSubscription(app))
		// Phase D2: per-feature grant authoring (admin-only, OZ_ADMIN_KEY).
		se.Router.POST("/api/v1/admin/subscriptions/{id}/feature-grants", handleAdminSetFeatureGrants(app))
		se.Router.POST("/api/v1/admin/tenants/{id}/devices/{deviceId}/revoke", handleAdminRevokeDevice(app))
		se.Router.DELETE("/api/v1/admin/tenants/{id}", handleAdminDeleteTenant(app))
		se.Router.GET("/api/v1/admin/health", handleAdminHealth(app))
		// Admin dashboard stats (ADR #42 Phase 3+) — real aggregates.
		se.Router.GET("/api/v1/admin/stats", handleAdminStats(app))
		// Midtrans Snap checkout (see midtrans_checkout.go) — session-authed
		// web endpoint like /api/v1/web/*: the id-locale pricing button
		// requests a snap token for a tier + period, which Snap.js opens.
		se.Router.POST(midtransSnapPath, handleMidtransSnap(app))
		// Paddle Billing webhook — signature-verified, server-to-server (see
		// paddle_webhook.go). NOT behind the web CORS allowlist: Paddle sends
		// no Origin, and the Paddle-Signature header is the gate.
		se.Router.POST(paddleWebhookPath, handlePaddleWebhook(app))
		// Midtrans payment-notification webhook — signature-verified,
		// server-to-server (see midtrans_webhook.go). NOT behind the web CORS
		// allowlist: Midtrans sends no Origin, and the signature_key is the
		// gate.
		se.Router.POST(midtransWebhookPath, handleMidtransWebhook(app))
		// P8-2: Machine-level revocation is integrated into the /status
		// endpoint (send revoke:true with machine_id in the request body).
		// /api/health: PocketBase's built-in endpoint registers before this
		// hook, so it can't be replaced by re-registering the route; a root
		// middleware short-circuits it with our extended payload (health.go).
		bindHealthOverride(app, se)

		// Warn-only migrations (trial_email_log rule repair,
		// password_rotation_state): a failure degrades a background
		// feature, never the licence API, so it logs and boot proceeds
		// — the opposite contract from bootMigrations above. Both run
		// before the schedulers and the rotation hook that read them.
		runWarnOnlyBootMigrations(app)
		// Federated identity links (ADR #54): created programmatically
		// so a fresh volume and an existing one take the same path.
		// Fail closed like the main migration list: identity routes
		// are already mounted above and must not answer without
		// their collections.
		if err := runBootMigrations(identityBootMigrations(app)); err != nil {
			return err
		}
		bindPasswordRotationHook(app)
		// Daily background scanners: trial-to-paid emails (C2.2),
		// paused-subscription auto-resume (LSE-15), admin password
		// rotation reminders, and build-integrity alerts (ADR #57
		// §2.4). See bootSchedulers for the roster.
		startBootSchedulers(app)

		// Generic-API lock sweep: every non-system collection superuser-only
		// and the default users auth collection removed/locked, so the
		// PocketBase generic /api/collections endpoints expose nothing to
		// non-superusers (see ensureGenericAPILocked). Runs after every
		// ensure* migration so collections they create are swept too.
		if err := ensureGenericAPILocked(app); err != nil {
			return err
		}

		// ── Root → PocketBase admin UI redirect ───────────────────
		// The bare domain (https://license.kasir.mu) 301-redirects to
		// the PocketBase admin console at /_/ — which then auto-navigates
		// to #/login when no session exists. Done server-side so the
		// redirect can't be confused with a proxy loop (Cloudflare Page
		// Rules reject this exact target for that reason).
		se.Router.BindFunc(func(e *core.RequestEvent) error {
			if e.Request.URL.Path == "/" || e.Request.URL.Path == "" {
				return e.Redirect(http.StatusMovedPermanently, "/_/")
			}
			return e.Next()
		})

		return se.Next()
	}
}

// bootMigration is one idempotent boot-time schema step. The name is
// carried into the wrapped error so a refused boot names the migration
// that refused, not just the underlying PocketBase failure.
type bootMigration struct {
	name string
	run  func() error
}

// runBootMigrations runs migrations in order and returns the first
// refusal, wrapped with the migration's name. Later migrations do not
// run: several depend on earlier ones (manual payment provider on the
// payment_provider field, relation collections on tenants), and boot
// must fail closed rather than serve a half-migrated volume.
func runBootMigrations(migrations []bootMigration) error {
	for _, migration := range migrations {
		if err := migration.run(); err != nil {
			return fmt.Errorf("boot migration %s: %w", migration.name, err)
		}
	}
	return nil
}

// bootMigrations is the ordered fail-closed migration list the serve
// handler runs before mounting routes. Every step is idempotent: a
// fresh volume imports the embedded schema first and the field/collection
// ensures then no-op, while an existing volume predating a feature gets
// exactly the missing pieces added in place. Order constraints that
// matter: collections before every field ensure; payment_provider
// before its manual-value widening; tenants before the relation
// collections that point at it. Each ensure's own doc carries its why.
func bootMigrations(app core.App) []bootMigration {
	return []bootMigration{
		{"collections", func() error { return ensureCollections(app) }},
		{"api-key-lookup-field", func() error { return ensureAPIKeyLookupField(app) }},
		{"region-field", func() error { return ensureRegionField(app) }},
		{"email-verified-field", func() error { return ensureEmailVerifiedField(app) }},
		{"password-hash-field", func() error { return ensurePasswordHashField(app) }},
		{"password-reset-at-field", func() error { return ensurePasswordResetAtField(app) }},
		{"is-trial-field", func() error { return ensureIsTrialField(app) }},
		{"midtrans-fields", func() error { return ensureMidtransFields(app) }},
		{"payment-provider-field", func() error { return ensurePaymentProviderField(app) }},
		{"manual-payment-provider", func() error { return ensureManualPaymentProvider(app) }},
		{"bundle-id-field", func() error { return ensureBundleIDField(app) }},
		{"trial-registrations", func() error { return ensureTrialRegistrations(app) }},
		{"trial-claims", func() error { return ensureTrialClaims(app) }},
		{"trial-fraud-hashes", func() error { return ensureTrialFraudHashes(app) }},
		{"pause-fields", func() error { return ensurePauseFields(app) }},
		{"enterprise-approvals", func() error { return ensureEnterpriseApprovals(app) }},
		{"tenant-region-events", func() error { return ensureTenantRegionEvents(app) }},
		{"release-channels", func() error { return ensureReleaseChannels(app) }},
		{"build-integrity-reports", func() error { return ensureBuildIntegrityReports(app) }},
		{"build-integrity-alert-state", func() error { return ensureBuildIntegrityAlertState(app) }},
		{"addons-field", func() error { return ensureAddonsField(app) }},
		{"feature-grants-field", func() error { return ensureFeatureGrantsField(app) }},
		{"hardware-fingerprint-field", func() error { return ensureTenantMachinesHardwareFingerprint(app) }},
		{"midtrans-checkout-intents", func() error { return ensureMidtransCheckoutIntentsCollection(app) }},
	}
}

// identityBootMigrations are the federated-identity collections (ADR
// #54). They run after route registration for historical reasons but
// keep the fail-closed contract: a refusal still aborts boot.
func identityBootMigrations(app core.App) []bootMigration {
	return []bootMigration{
		{"tenant-identities", func() error { return ensureTenantIdentitiesCollection(app) }},
		{"identity-events", func() error { return ensureIdentityEventsCollection(app) }},
	}
}

// warnOnlyBootMigrations are the boot steps whose failure must NOT
// refuse boot: the trial-email idempotency log and the password
// rotation state back background scanners, and a licence server that
// refuses to serve because a reminder table is broken trades a
// degraded feature for a total outage. A var so tests can inject a
// failing step and pin that boot proceeds.
var warnOnlyBootMigrations = func(app core.App) []bootMigration {
	return []bootMigration{
		{"trial-email-log", func() error { return ensureTrialEmailLogCollection(app) }},
		{"password-rotation-state", func() error { return ensurePasswordRotationStateCollection(app) }},
	}
}

// runWarnOnlyBootMigrations runs every warn-only step, logging each
// failure and continuing: one broken background table must not stop
// the other step, the schedulers, or boot itself.
func runWarnOnlyBootMigrations(app core.App) {
	for _, migration := range warnOnlyBootMigrations(app) {
		if err := migration.run(); err != nil {
			log.Printf("warning: boot migration %s failed: %v", migration.name, err)
		}
	}
}

// bootScheduler is one daily background scanner started at boot.
type bootScheduler struct {
	name  string
	start func(app core.App)
}

// bootSchedulers is the daily-scanner roster: trial-to-paid milestone
// emails, paused-subscription auto-resume, admin password rotation
// reminders, and build-integrity alerts. A var so tests can substitute
// recorders and pin that boot launches each scanner exactly once,
// instead of leaking real daily loops out of every boot test.
var bootSchedulers = []bootScheduler{
	{"trial-email", startTrialEmailScheduler},
	{"auto-resume", startAutoResumeScanner},
	{"password-rotation", startPasswordRotationScheduler},
	{"build-integrity", startBuildIntegrityScheduler},
}

// startBootSchedulers launches every boot scheduler in its own
// goroutine; each scanner owns its own daily timing from there.
func startBootSchedulers(app core.App) {
	for _, scheduler := range bootSchedulers {
		go scheduler.start(app)
	}
}

// ensureSuperuserOnlyRules normalizes an existing collection's API rules to
// superuser-only (nil). LSE-5 repair: several older migrations created
// collections with empty-string rules under the assumption that "" meant
// "server-only" — in PocketBase the semantics are the opposite: a nil rule
// means superuser-only, while an EMPTY STRING rule means EVERYBODY
// (including unauthenticated guests) through the generic
// /api/collections/{name}/records endpoints. Any deployment whose
// trial_registrations / trial_claims / enterprise_approvals /
// trial_email_log / password_rotation_state collections were created by
// those migrations exposed rows to anonymous read/write; this repair runs
// idempotently on every boot (schema-fresh collections already have all-nil
// rules and no-op here).
func ensureSuperuserOnlyRules(app core.App, coll *core.Collection) error {
	if coll.ListRule == nil && coll.ViewRule == nil && coll.CreateRule == nil &&
		coll.UpdateRule == nil && coll.DeleteRule == nil {
		return nil // already superuser-only
	}
	coll.ListRule = nil
	coll.ViewRule = nil
	coll.CreateRule = nil
	coll.UpdateRule = nil
	coll.DeleteRule = nil
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("failed to normalize %s API rules to superuser-only: %w", coll.Name, err)
	}
	log.Printf("migrated: normalized %s API rules to superuser-only (LSE-5 repair: empty-string rules were PUBLIC)", coll.Name)
	return nil
}

// ensureGenericAPILocked sweeps EVERY non-system collection to
// superuser-only API rules (nil) and removes the default PocketBase
// `users` auth collection when it holds no records (locking it to nil
// rules and warning when it does, so unknown accounts stay auditable
// instead of being silently destroyed).
//
// Why: pb_schema.json historically granted any authenticated identity
// full CRUD on the core business collections, and a fresh PocketBase
// volume ships a `users` auth collection with public registration.
// Together that chain gave anyone who registered an account full
// read/write/delete on license_keys (key plaintext), tenants,
// subscriptions, and tenant_machines through the generic
// /api/collections/{name}/records endpoints. No legitimate client uses
// the generic API as a non-superuser: every access path is a Go handler
// in superuser context or operator tooling with a superuser token, so
// the sweep is unconditional. It also covers collections created by
// future migrations that forget nil rules. Idempotent; runs every boot.
func ensureGenericAPILocked(app core.App) error {
	colls, err := app.FindAllCollections()
	if err != nil {
		return fmt.Errorf("generic-API lock sweep: list collections: %w", err)
	}
	for _, coll := range colls {
		if coll.System {
			continue // _superusers and friends are PocketBase-owned
		}
		if coll.Name == "users" && coll.IsAuth() {
			records, err := app.FindAllRecords(coll.Name)
			if err != nil {
				return fmt.Errorf("generic-API lock sweep: count users records: %w", err)
			}
			if len(records) == 0 {
				if err := app.Delete(coll); err != nil {
					return fmt.Errorf("generic-API lock sweep: delete default users collection: %w", err)
				}
				log.Println("migrated: deleted default users auth collection (public registration; no records)")
				continue
			}
			log.Printf("WARNING: default users auth collection holds %d record(s); locking rules to superuser-only - audit these accounts, they were publicly registerable", len(records))
		}
		if err := ensureSuperuserOnlyRules(app, coll); err != nil {
			return err
		}
	}
	return nil
}

// ensureCollections verifies that every business collection the license API
// depends on exists, importing the embedded pb_schema.json on first boot
// when any is missing (idempotent). Without this, a fresh deployment boots
// "healthy" but every /activate, /renew, and /status call fails with
// "collections not found" until an operator manually imports the schema.
//
// ImportCollectionsByMarshaledJSON runs in a single transaction; deleteMissing
// is false so existing collections are never dropped.
func ensureCollections(app core.App) error {
	for _, name := range requiredCollections {
		if _, err := app.FindCollectionByNameOrId(name); err == nil {
			continue // collection already exists
		}
		// At least one required collection is missing — import the full
		// embedded schema (idempotent for the collections that exist).
		log.Printf("missing required collection %q — importing pb_schema.json", name)
		if err := app.ImportCollectionsByMarshaledJSON(pbSchemaJSON, false); err != nil {
			return fmt.Errorf("failed to auto-import pb_schema.json: %w", err)
		}
		return nil
	}
	return nil
}

// ensureAPIKeyLookupField adds the `api_key_lookup` field (and its unique
// partial index) to the tenants collection if it doesn't exist yet.
//
// Fresh deployments receive the field via the embedded pb_schema.json. This
// migration covers pb_data volumes created before api_key hashing, so the
// deterministic lookup column used by findTenantByAPIKey is always present.
// The index is partial (excluding empty values) so legacy rows that haven't
// been lazily migrated yet don't collide on the empty string.
func ensureAPIKeyLookupField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found: %w", err)
	}
	if collection.Fields.GetByName("api_key_lookup") != nil {
		return nil
	}
	collection.Fields.Add(&core.TextField{Name: "api_key_lookup", Hidden: true})
	collection.Indexes = append(collection.Indexes,
		"CREATE UNIQUE INDEX idx_tenants_api_key_lookup ON tenants (api_key_lookup) WHERE api_key_lookup IS NOT NULL AND api_key_lookup != ''")
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add api_key_lookup field: %w", err)
	}
	log.Println("migrated tenants collection: added api_key_lookup field + unique partial index")
	return nil
}

// ensureRegionField adds the tenants.region select field to existing
// deployments that predate it (fresh boots get it from the embedded
// pb_schema.json). Idempotent: no-op once the field exists.
//
// ADR #59 §2.1a sequencing step 1: the tenants collection had NO region field
// at all. The value is the RESIDENCY axis (a deployment selector from the
// closed RegionCode set in kasirmu-core/src/regional.rs) and is deliberately
// not an ISO-3166 market code — the market anchor lives on the tenant's own
// database as legal_entities.country_code.
//
// Existing records are backfilled to `global`, which is the launch
// region and means "no residency commitment yet" (ADR #59 §Q6) — the correct
// semantics for every tenant that predates the field, since no other region
// has ever existed. PocketBase does not apply a select field's default to
// existing rows, so the backfill is explicit.
func ensureRegionField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found: %w", err)
	}
	if collection.Fields.GetByName("region") == nil {
		collection.Fields.Add(&core.SelectField{
			Name:      "region",
			MaxSelect: 1,
			Values:    []string{regionGlobal},
			Help:      regionFieldHelp,
		})
		if err := app.Save(collection); err != nil {
			return fmt.Errorf("failed to add region field: %w", err)
		}
		log.Println("migrated tenants collection: added region field")
	}
	return backfillTenantRegions(app)
}

// backfillTenantRegions sets region = `global` on any tenants row that has
// no region yet. Separate from ensureRegionField so it also repairs rows a
// partial migration left blank, and so it is idempotent on its own.
//
// Records are read and saved one at a time rather than by raw SQL: PocketBase
// owns this schema, and going around it with an UPDATE would bypass whatever
// record validation the collection carries.
func backfillTenantRegions(app core.App) error {
	records, err := app.FindAllRecords("tenants")
	if err != nil {
		return fmt.Errorf("failed to list tenants for region backfill: %w", err)
	}
	backfilled := 0
	for _, rec := range records {
		if strings.TrimSpace(rec.GetString("region")) != "" {
			continue
		}
		rec.Set("region", regionGlobal)
		if err := app.Save(rec); err != nil {
			return fmt.Errorf("failed to backfill region for tenant %s: %w", rec.Id, err)
		}
		backfilled++
	}
	if backfilled > 0 {
		log.Printf("migrated tenants collection: backfilled region=%s on %d tenant(s)", regionGlobal, backfilled)
	}
	return nil
}

// regionGlobal is the only residency region at launch (ADR #59 §Q6). It mirrors
// RegionCode::Global in kasirmu-core/src/regional.rs and the values list in the
// embedded pb_schema.json; three spellings of one region would be a routing bug
// that looks like a data bug, so the literal is named once per process.
const regionGlobal = "global"

// regionFieldHelp documents the residency axis on the schema itself, so the
// distinction from the market anchor survives a reader who never opens ADR #59.
//
// Deliberately short: PocketBase caps a field's help string at 300 characters,
// and that cap is load-bearing here — expanding this text is what broke the
// migration the first time it ran. The full ruling is in ADR #59 §2.2/§Q2; this
// is the pointer, not a copy of it.
const regionFieldHelp = "Residency (which deployment holds this tenant's data), NOT the market anchor " +
	"— that is legal_entities.country_code. Closed set, admin-only (ADR #59 §2.2/§Q2)."

// ensureEmailVerifiedField adds the tenants.email_verified bool to existing
// deployments that predate it (fresh boots get it from the embedded
// pb_schema.json). Idempotent: no-op once the field exists. Existing
// records default to false — which is the correct semantics (only
// verify-otp flips it to true).
func ensureEmailVerifiedField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found: %w", err)
	}
	if collection.Fields.GetByName("email_verified") != nil {
		return nil
	}
	collection.Fields.Add(&core.BoolField{
		Name: "email_verified",
		Help: "True once the tenant has completed OTP verification (verify-otp). Set false on self-signup and on webhook-created tenants; the dashboard shows this state.",
	})
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add email_verified field: %w", err)
	}
	log.Println("migrated tenants collection: added email_verified field")
	return nil
}

// ensurePasswordHashField adds the hidden tenants.password_hash text field
// to existing deployments that predate password login (fresh boots get it
// from the embedded pb_schema.json). Idempotent: no-op once the field
// exists. Existing records keep an empty password_hash — the correct
// semantics, since only the account holder (via an authenticated session)
// can set one.
func ensurePasswordHashField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found: %w", err)
	}
	if collection.Fields.GetByName("password_hash") != nil {
		return nil
	}
	collection.Fields.Add(&core.TextField{
		Name:   "password_hash",
		Hidden: true,
		Help:   "Bcrypt hash of the optional web login password (set via the account dashboard). Empty for OTP-only accounts; login-with-password requires this field.",
	})
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add password_hash field: %w", err)
	}
	log.Println("migrated tenants collection: added password_hash field")
	return nil
}

// warnAdminTenantState reports (once per boot, read-only) whether the
// deployment's admin identity has the tenants row the admin reservation
// guard now hard-requires. createTenant refuses self-signup for the admin
// email on every registration path, so the row can only exist if it was
// provisioned out of band (Paddle webhook, seed, or manual creation):
//   - missing row: the owner cannot provision the account themselves and
//     adminAuth has nothing to map a session to — fix out of band.
//   - row with email_verified=false: login never reads the flag, so an
//     unverified admin row is exactly what a pre-guard self-signup squat
//     looks like; verify inbox ownership or rotate its password before
//     trusting admin access.
//
// This logs and returns; it NEVER creates or edits a row and never fails
// boot — unlike the ensure* migrations above, there is nothing to repair
// automatically and a missing admin row is an operator decision.
func warnAdminTenantState(app core.App) {
	adminEmail := strings.TrimSpace(os.Getenv("OZ_ADMIN_EMAIL"))
	if adminEmail == "" {
		adminEmail = defaultAdminEmail
	}
	// Stored emails are lowercase (normalizeEmail at every write path).
	tenant, _ := app.FindFirstRecordByData("tenants", "email", strings.ToLower(adminEmail))
	if tenant == nil {
		log.Printf("WARNING: no tenants row for the admin identity %q — self-signup for it is refused, so provision it out of band (Paddle webhook or manual creation) before the owner can sign in", adminEmail)
		return
	}
	if !tenant.GetBool("email_verified") {
		log.Printf("WARNING: the admin tenants row for %q exists but is not email_verified — if this row was not provisioned deliberately, treat it as a possible pre-guard self-signup squat (verify inbox ownership via verify-otp or rotate its password)", adminEmail)
	}
}

// ensurePasswordResetAtField adds the tenants.password_reset_at date field
// to existing deployments that predate the forgot-password flow (fresh
// boots get it from the embedded pb_schema.json). Idempotent: no-op once
// the field exists. Existing records keep a zero value — the correct
// semantics, since the 7-day reset cooldown only starts after a completed
// reset (see web_password.go).
func ensurePasswordResetAtField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found: %w", err)
	}
	if collection.Fields.GetByName("password_reset_at") != nil {
		return nil
	}
	collection.Fields.Add(&core.DateField{Name: "password_reset_at"})
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add password_reset_at field: %w", err)
	}
	log.Println("migrated tenants collection: added password_reset_at field")
	return nil
}

// ensureIsTrialField adds the license_keys.is_trial bool to existing
// deployments that predate segmented trials (fresh boots get it from the
// embedded pb_schema.json). Idempotent: no-op once the field exists.
// Existing records default to false — the correct semantics, since only
// trial keys minted going forward are marked (paid keys never are).
func ensureIsTrialField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("license_keys")
	if err != nil {
		return fmt.Errorf("license_keys collection not found: %w", err)
	}
	if collection.Fields.GetByName("is_trial") != nil {
		return nil
	}
	collection.Fields.Add(&core.BoolField{
		Name: "is_trial",
		Help: "True for segmented-trial keys (C2.1): activation mints a short Plus/Pro license from the request's trial_vertical instead of the key's own tier/expiry/quota. Paid keys leave this unset.",
	})
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add is_trial field: %w", err)
	}
	log.Println("migrated license_keys collection: added is_trial field")
	return nil
}

// ensureMidtransFields adds the midtrans_sub_id / midtrans_order_id text
// fields to license_keys and subscriptions for existing deployments that
// predate the Midtrans webhook (fresh boots get them from the embedded
// pb_schema.json). Idempotent: no-op once both fields exist. Existing
// records keep empty values — they were minted by the Paddle webhook.
func ensureMidtransFields(app core.App) error {
	for _, name := range []string{"license_keys", "subscriptions"} {
		collection, err := app.FindCollectionByNameOrId(name)
		if err != nil {
			return fmt.Errorf("%s collection not found: %w", name, err)
		}
		if collection.Fields.GetByName("midtrans_sub_id") != nil && collection.Fields.GetByName("midtrans_order_id") != nil {
			continue
		}
		if collection.Fields.GetByName("midtrans_sub_id") == nil {
			collection.Fields.Add(&core.TextField{
				Name: "midtrans_sub_id",
				Max:  100,
				Help: "Midtrans Subscription API subscription id this record mirrors — the lookup key for recurring-charge refreshes.",
			})
		}
		if collection.Fields.GetByName("midtrans_order_id") == nil {
			collection.Fields.Add(&core.TextField{
				Name: "midtrans_order_id",
				Max:  100,
				Help: "Midtrans order_id of the most recent charge that provisioned/refreshed this record.",
			})
		}
		if err := app.Save(collection); err != nil {
			return fmt.Errorf("failed to add midtrans fields to %s: %w", name, err)
		}
		log.Printf("migrated %s collection: added midtrans_sub_id / midtrans_order_id fields", name)
	}
	return nil
}

// ensureManualPaymentProvider appends "manual" to the payment_provider
// select values on license_keys and subscriptions (admin dashboard grants
// for transfer-paid customers, ADR #42 Phase 4). Deployments whose field
// was created by ensurePaymentProviderField carry only paddle|midtrans;
// fresh boots get all three from the embedded pb_schema.json. Idempotent.
func ensureManualPaymentProvider(app core.App) error {
	for _, name := range []string{"license_keys", "subscriptions"} {
		collection, err := app.FindCollectionByNameOrId(name)
		if err != nil {
			return fmt.Errorf("%s collection not found: %w", name, err)
		}
		rawField := collection.Fields.GetByName("payment_provider")
		if rawField == nil {
			continue // field absent — ensurePaymentProviderField adds it
		}
		field, ok := rawField.(*core.SelectField)
		if !ok {
			// Present but not a select is schema corruption, not the
			// absent-field deferral above: manual grants would fail
			// validation at grant time, so refuse boot instead.
			return fmt.Errorf("%s payment_provider field is not a select field", name)
		}
		known := false
		for _, v := range field.Values {
			if v == "manual" {
				known = true
				break
			}
		}
		if known {
			continue
		}
		field.Values = append(field.Values, "manual")
		if err := app.Save(collection); err != nil {
			return fmt.Errorf("failed to add manual to %s payment_provider: %w", name, err)
		}
		log.Printf("migrated %s collection: payment_provider now accepts manual grants", name)
	}
	return nil
}

// ensurePaymentProviderField adds the payment_provider select field
// ("paddle" | "midtrans") to license_keys and subscriptions for existing
// deployments that predate the Midtrans webhook (fresh boots get it from the
// embedded pb_schema.json). Idempotent: no-op once the field exists. Existing
// records backfill to "paddle" — everything before Midtrans was Paddle-minted;
// the webhooks set the value explicitly going forward.
func ensurePaymentProviderField(app core.App) error {
	for _, name := range []string{"license_keys", "subscriptions"} {
		collection, err := app.FindCollectionByNameOrId(name)
		if err != nil {
			return fmt.Errorf("%s collection not found: %w", name, err)
		}
		if collection.Fields.GetByName("payment_provider") == nil {
			collection.Fields.Add(&core.SelectField{
				Name:      "payment_provider",
				Values:    []string{"paddle", "midtrans"},
				MaxSelect: 1,
				Help:      "Billing provider that issued this record: \"paddle\" (global, USD cards) or \"midtrans\" (Indonesian QRIS/VA/e-wallet, fixed IDR). Backfilled to paddle for pre-Midtrans records.",
			})
			if err := app.Save(collection); err != nil {
				return fmt.Errorf("failed to add payment_provider to %s: %w", name, err)
			}
			log.Printf("migrated %s collection: added payment_provider field", name)
		}

		// Backfill existing records (a deployment that already had the field
		// never needs this — webhooks always set it).
		records, err := app.FindAllRecords(name)
		if err != nil {
			return fmt.Errorf("failed to list %s for payment_provider backfill: %w", name, err)
		}
		for _, rec := range records {
			if rec.GetString("payment_provider") == "" {
				rec.Set("payment_provider", "paddle")
				if err := app.Save(rec); err != nil {
					return fmt.Errorf("failed to backfill payment_provider for %s %q: %w", name, rec.Id, err)
				}
			}
		}
		if len(records) > 0 {
			log.Printf("migrated %s collection: backfilled payment_provider=paddle on %d record(s)", name, len(records))
		}
	}
	return nil
}

// ensureBundleIDField adds the license_keys / subscriptions bundle_id text
// field for existing deployments that predate the vertical-bundle checkout
// (fresh boots get it from the embedded pb_schema.json). Idempotent: no-op
// once the field exists. Existing records keep empty values — the webhook
// sets it at mint for bundle purchases and refresh falls back to it on
// renewals.
func ensureBundleIDField(app core.App) error {
	for _, name := range []string{"license_keys", "subscriptions"} {
		collection, err := app.FindCollectionByNameOrId(name)
		if err != nil {
			return fmt.Errorf("%s collection not found: %w", name, err)
		}
		if collection.Fields.GetByName("bundle_id") != nil {
			continue
		}
		collection.Fields.Add(&core.TextField{
			Name: "bundle_id",
			Max:  64,
			Help: "Vertical-bundle id (subscription-tiers.md §3, C3.2) this license was purchased with — \"restaurant_starter\" widens the Plus quota block with the kds workspace type. Set at webhook mint; renewals fall back to it when the charge notification carries no bundle.",
		})
		if err := app.Save(collection); err != nil {
			return fmt.Errorf("failed to add bundle_id to %s: %w", name, err)
		}
		log.Printf("migrated %s collection: added bundle_id field", name)
	}
	return nil
}

// ensureTrialRegistrations creates the trial_registrations collection for
// deployments that predate the hardware-fingerprint trial lock
// (SPEC-2026-TRIAL-LOCK). Fresh boots get it from the embedded
// pb_schema.json; this is the idempotent in-place upgrade for already-
// provisioned pb_data volumes so POST /api/v1/license/trial and the
// activation-time trial gate always find their collection.
func ensureTrialRegistrations(app core.App) error {
	if existing, err := app.FindCollectionByNameOrId("trial_registrations"); err == nil {
		// LSE-5 repair: normalize legacy empty-string (PUBLIC) rules.
		return ensureSuperuserOnlyRules(app, existing)
	}
	coll := core.NewBaseCollection("trial_registrations")
	// LSE-6: resolve the relation target dynamically — the schema stores a
	// collection ID (e.g. 64d11bd2cc57a18), not the name; a literal
	// "tenants" fails relation validation whenever this creator path
	// actually runs (production usually pre-creates the collection via the
	// embedded schema import instead).
	tenantsColl, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found (required before creating trial_registrations): %w", err)
	}
	coll.Fields.Add(&core.TextField{Name: "hardware_fingerprint", Required: true, Max: 128})
	coll.Fields.Add(&core.DateField{Name: "first_seen_at", Required: true})
	coll.Fields.Add(&core.DateField{Name: "trial_expires_at", Required: true})
	coll.Fields.Add(&core.SelectField{Name: "platform", Required: true, Values: []string{"windows", "android", "linux", "macos", "unknown"}, MaxSelect: 1})
	coll.Fields.Add(&core.TextField{Name: "app_version", Required: true, Max: 32})
	coll.Fields.Add(&core.RelationField{Name: "tenant_id", CollectionId: tenantsColl.Id, MaxSelect: 1})
	coll.Fields.Add(&core.TextField{Name: "ip_address", Max: 64})
	coll.Indexes = append(coll.Indexes,
		"CREATE UNIQUE INDEX idx_trial_registrations_hw ON trial_registrations (hardware_fingerprint) WHERE hardware_fingerprint IS NOT NULL AND hardware_fingerprint != ''")
	// Superuser-only (LSE-5): a nil rule means superusers only; the old
	// empty-string rules meant PUBLIC guest access.
	coll.CreateRule = nil
	coll.ListRule = nil
	coll.ViewRule = nil
	coll.UpdateRule = nil
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("failed to create trial_registrations collection: %w", err)
	}
	log.Println("migrated: created trial_registrations collection (hardware-fingerprint trial lock)")
	return nil
}

// ensureTrialClaims creates the trial_claims collection for deployments
// that predate the lightweight repeat-email detector (hash of email +
// device id, recorded per successful trial claim — see recordTrialClaim in
// trial.go). Fresh boots get it from the embedded pb_schema.json; this is
// the idempotent in-place upgrade for already-provisioned pb_data volumes.
// ensureAddonsField adds the addons JSON array field to license_keys
// (C4.3 add-on marketplace). Idempotent — skips if the field already exists.
func ensureAddonsField(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("license_keys")
	if err != nil {
		return fmt.Errorf("license_keys collection not found: %w", err)
	}
	if collection.Fields.GetByName("addons") != nil {
		return nil // already exists
	}
	collection.Fields.Add(&core.TextField{
		Name: "addons",
		Max:  1024,
		Help: "C4.3: JSON array of add-on identifiers purchased with this license.",
	})
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add addons to license_keys: %w", err)
	}
	log.Println("migrated license_keys collection: added addons field")
	return nil
}

// ensureEnterpriseApprovals creates the enterprise_approvals collection for
// storing approval codes used by the enterprise self-serve trial (C4.2, §19).
// Codes are generated by the admin endpoint and redeemed by prospects.
func ensureEnterpriseApprovals(app core.App) error {
	if existing, err := app.FindCollectionByNameOrId("enterprise_approvals"); err == nil {
		// LSE-5 repair: legacy migrations left listRule/viewRule as an
		// empty string — PUBLIC guest reads of the approval codes.
		return ensureSuperuserOnlyRules(app, existing)
	}
	coll := core.NewBaseCollection("enterprise_approvals")
	coll.Fields.Add(&core.TextField{Name: "code", Required: true, Max: 64, Min: 8})
	coll.Fields.Add(&core.TextField{Name: "email", Max: 254})
	coll.Fields.Add(&core.TextField{Name: "prospect_name", Max: 256})
	coll.Fields.Add(&core.SelectField{Name: "status", Required: true, Values: []string{"unused", "redeemed", "expired"}, MaxSelect: 1})
	coll.Fields.Add(&core.TextField{Name: "created_by", Max: 256})
	// Superuser-only (LSE-5): nil rules; the old empty-string list/view
	// rules exposed every approval code to anonymous reads.
	coll.ListRule = nil
	coll.ViewRule = nil
	coll.CreateRule = nil // only server-side
	coll.UpdateRule = nil
	coll.DeleteRule = nil
	coll.Indexes = append(coll.Indexes,
		"CREATE UNIQUE INDEX idx_enterprise_approvals_code ON enterprise_approvals (code)",
		"CREATE INDEX idx_enterprise_approvals_status ON enterprise_approvals (status)")
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("failed to create enterprise_approvals collection: %w", err)
	}
	log.Println("migrated: created enterprise_approvals collection (enterprise self-serve trial)")
	return nil
}

// ensureTenantRegionEvents creates the durable audit collection for residency
// moves (ADR #59 §2.1a step 3).
//
// Why a row and not just the log line handleAdminUpdateTenant emits: a region
// change moves where a tenant's DATA lives, so "why did this tenant's data
// move" is precisely the question an incident review asks — and a log line is
// rotated away while the answer must outlive the deploy that produced it. The
// row records actor, from-region, to-region and the reason.
//
// Superuser-only (LSE-5): the rules are nil, NOT the empty string. An empty
// string is PUBLIC in PocketBase, which is exactly the repair
// ensureSuperuserOnlyRules exists to apply to older collections — so a new
// collection must never be born with one.
func ensureTenantRegionEvents(app core.App) error {
	if existing, err := app.FindCollectionByNameOrId(tenantRegionEventsCollection); err == nil {
		return ensureSuperuserOnlyRules(app, existing)
	}
	tenantsColl, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found (required before creating %s): %w", tenantRegionEventsCollection, err)
	}
	coll := core.NewBaseCollection(tenantRegionEventsCollection)
	coll.Fields.Add(&core.RelationField{Name: "tenant_id", Required: true, CollectionId: tenantsColl.Id, MaxSelect: 1})
	// The actor is whoever held the admin credential when the move ran. Stored
	// as the resolved agent string rather than a user id, because admin auth is
	// a shared key or an admin-tenant session and neither is a stable user row.
	coll.Fields.Add(&core.TextField{Name: "actor", Required: true, Max: 256})
	coll.Fields.Add(&core.TextField{Name: "from_region", Max: 64})
	coll.Fields.Add(&core.TextField{Name: "to_region", Required: true, Max: 64})
	coll.Fields.Add(&core.TextField{Name: "reason", Required: true, Max: 1024})
	// created/updated are NOT implicit on a programmatically-built collection —
	// unlike the JSON schema import, NewBaseCollection starts with only the id.
	// The index below references created, so the fields must be added first;
	// omitting them is what made the first version of this migration fail with
	// "no such column: created".
	coll.Fields.Add(&core.AutodateField{Name: "created", OnCreate: true})
	coll.Fields.Add(&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true})
	coll.ListRule = nil
	coll.ViewRule = nil
	coll.CreateRule = nil
	coll.UpdateRule = nil
	coll.DeleteRule = nil
	// Append-only by convention: no endpoint exposes an update or delete. The
	// index makes "what happened to this tenant" a cheap query, which is the
	// only read the collection is for.
	coll.Indexes = append(coll.Indexes,
		"CREATE INDEX idx_tenant_region_events_tenant ON tenant_region_events (tenant_id, created)")
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("failed to create %s collection: %w", tenantRegionEventsCollection, err)
	}
	log.Printf("migrated: created %s collection (ADR #59 region-change audit trail)", tenantRegionEventsCollection)
	return nil
}

// tenantRegionEventsCollection is the audit collection name, named once so the
// writer, the migration and the tests cannot drift apart.
const tenantRegionEventsCollection = "tenant_region_events"

// recordRegionChange appends one durable audit row for a residency move.
//
// Best-effort by design, and the direction matters: the field write has already
// committed by the time this runs, so failing the request here would report an
// error for a change that DID happen — the operator would retry and see an
// idempotent no-op, which is a worse lie than a missing audit line. The loss is
// logged instead, so it is visible rather than silent.
//
// The same reasoning ADR #59 §2.1a uses for the ordering applies: record the
// reason before flipping the pointer, never after.
func recordRegionChange(app core.App, tenantID, actor, from, to, reason string) {
	coll, err := app.FindCollectionByNameOrId(tenantRegionEventsCollection)
	if err != nil {
		log.Printf("region audit: collection %s unavailable, event dropped (tenant=%s %s→%s reason=%q): %v",
			tenantRegionEventsCollection, tenantID, from, to, reason, err)
		return
	}
	rec := core.NewRecord(coll)
	rec.Set("tenant_id", tenantID)
	rec.Set("actor", actor)
	rec.Set("from_region", from)
	rec.Set("to_region", to)
	rec.Set("reason", reason)
	if err := app.Save(rec); err != nil {
		log.Printf("region audit: failed to record tenant=%s %s→%s (reason=%q): %v",
			tenantID, from, to, reason, err)
	}
}

// releaseChannelsCollection holds the accepted APK signing-certificate pins
// per release channel (ADR #57 §Q-B option A).
//
// The name is a const so the migration, the admin writer and the tests cannot
// drift apart — the same discipline `tenantRegionEventsCollection` follows.
const releaseChannelsCollection = "release_channels"

// ensureReleaseChannels creates the release-channel pin store (ADR #57 §Q-B).
//
// **Why this collection exists.** ADR #57 §2.1 says the server compares a
// reported fingerprint "against the fingerprint(s) *it* holds for that tenant
// release channel" — but §Q-B found that phrase appeared nowhere else in the
// repository, so as originally written the comparison was against data nothing
// produced. This is that store. §Q-B chose a channel-keyed record over a
// per-tenant field because a keystore rotation is then ONE write rather than an
// N-tenant coordinated update.
//
// **The pin is a SET, not a scalar** (§Q-A option B): during a keystore
// rotation both the outgoing and incoming certificate must verify, so the field
// is a JSON array. A scalar would make rotation an outage.
//
// **Not an unbounded allow-list.** §Q-A is explicit that an attacker who could
// append to this set would have defeated §2.1, so membership is admin-authored
// only: this collection is superuser-only (nil rules) and no public endpoint
// touches it. The bound on set SIZE is enforced by the admin write path rather
// than by a schema constraint, because PocketBase's JSON field has no length
// rule; see `handleAdminSetReleasePins`.
//
// **Empty is meaningful, and means Unknown rather than Mismatch.** A channel
// with no pins has made no claim about the build, and
// `classify_build_fingerprint` (kasirmu-core) reads an empty accepted set as
// `Unknown` on purpose — treating it as a mismatch would refuse renewal for
// every tenant on a channel nobody has pinned yet.
func ensureReleaseChannels(app core.App) error {
	if existing, err := app.FindCollectionByNameOrId(releaseChannelsCollection); err == nil {
		return ensureSuperuserOnlyRules(app, existing)
	}
	coll := core.NewBaseCollection(releaseChannelsCollection)
	// The channel name. Today there is exactly one release keystore, so this is
	// a set of one — the indirection is chosen for the rotation path, not for a
	// multiplicity that exists yet.
	coll.Fields.Add(&core.TextField{Name: "channel", Required: true, Max: 64})
	// JSON array of accepted SHA-256 signing-certificate fingerprints. Stored as
	// JSON rather than a relation so a rotation is one atomic field write.
	coll.Fields.Add(&core.JSONField{Name: "accepted_pins", MaxSize: 64 * 1024})
	// Free-text note recording WHY the current set is what it is (e.g. "rotated
	// 2026-09-21, old cert kept until v0.0.40 is fully rolled out"). The next
	// operator reading a surprising pin needs this, and §Q-A's rotation clause is
	// unactionable without it.
	coll.Fields.Add(&core.TextField{Name: "note", Max: 1024})
	// The actor who last wrote the set, resolved the same way the region audit
	// resolves it (a shared key or an admin-tenant session — neither is a stable
	// user row).
	coll.Fields.Add(&core.TextField{Name: "updated_by", Max: 256})
	// created/updated are NOT implicit on a programmatically-built collection —
	// unlike a JSON schema import, NewBaseCollection starts with only the id. The
	// index below references created, so these must be added first; omitting them
	// is what made the region-audit migration fail with "no such column: created".
	coll.Fields.Add(&core.AutodateField{Name: "created", OnCreate: true})
	coll.Fields.Add(&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true})
	// Superuser-only. An empty-string rule would mean PUBLIC in PocketBase (LSE-5),
	// which on this collection would let anyone append a pin and defeat §2.1.
	coll.ListRule = nil
	coll.ViewRule = nil
	coll.CreateRule = nil
	coll.UpdateRule = nil
	coll.DeleteRule = nil
	// One row per channel: the upsert in the admin writer relies on this.
	coll.Indexes = append(coll.Indexes,
		"CREATE UNIQUE INDEX idx_release_channels_channel ON release_channels (channel)")
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("failed to create %s collection: %w", releaseChannelsCollection, err)
	}
	log.Printf("migrated: created %s collection (ADR #57 §Q-B release-channel pin store)", releaseChannelsCollection)
	return nil
}

func ensureTrialClaims(app core.App) error {
	if existing, err := app.FindCollectionByNameOrId("trial_claims"); err == nil {
		// LSE-5 repair: normalize legacy empty-string (PUBLIC) rules —
		// they exposed claim emails, device ids, and trial keys.
		return ensureSuperuserOnlyRules(app, existing)
	}
	coll := core.NewBaseCollection("trial_claims")
	// LSE-6: resolve the relation target dynamically (see
	// ensureTrialRegistrations) — a literal "tenants" fails relation
	// validation because the schema stores a collection ID.
	tenantsColl, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found (required before creating trial_claims): %w", err)
	}
	coll.Fields.Add(&core.TextField{Name: "claim_hash", Required: true, Pattern: "^[a-f0-9]{64}$", Min: 64, Max: 64})
	coll.Fields.Add(&core.TextField{Name: "email", Required: true, Max: 320})
	coll.Fields.Add(&core.TextField{Name: "device_id", Required: true, Max: 128})
	coll.Fields.Add(&core.RelationField{Name: "tenant_id", CollectionId: tenantsColl.Id, MaxSelect: 1})
	coll.Fields.Add(&core.NumberField{Name: "claim_count", Required: true, Min: types.Pointer(1.0), OnlyInt: true})
	coll.Fields.Add(&core.DateField{Name: "first_claimed_at", Required: true})
	coll.Fields.Add(&core.DateField{Name: "last_claimed_at", Required: true})
	coll.Fields.Add(&core.TextField{Name: "trial_keys", Max: 2048})
	coll.Indexes = append(coll.Indexes,
		"CREATE UNIQUE INDEX idx_trial_claims_hash ON trial_claims (claim_hash) WHERE claim_hash IS NOT NULL AND claim_hash != ''")
	// Superuser-only (LSE-5): nil rules; "" would be PUBLIC guest access.
	coll.CreateRule = nil
	coll.ListRule = nil
	coll.ViewRule = nil
	coll.UpdateRule = nil
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("failed to create trial_claims collection: %w", err)
	}
	log.Println("migrated: created trial_claims collection (lightweight repeat-email detector)")
	return nil
}

// ensurePauseFields adds the paused status value and paused_at/paused_until
// date fields to the subscriptions collection for existing deployments that
// predate the pause-subscription feature (C3.3). Fresh boots get these from
// the embedded pb_schema.json.
func ensurePauseFields(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("subscriptions")
	if err != nil {
		return fmt.Errorf("subscriptions collection not found: %w", err)
	}

	// Add "paused" to the status select if not present. A present but
	// non-select status field is schema corruption: pause/resume write
	// status values the schema would no longer constrain, so refuse
	// boot rather than silently skipping the widening.
	rawStatus := collection.Fields.GetByName("status")
	statusField, ok := rawStatus.(*core.SelectField)
	if rawStatus != nil && !ok {
		return fmt.Errorf("subscriptions status field is not a select field")
	}
	if ok {
		hasPaused := false
		for _, v := range statusField.Values {
			if v == "paused" {
				hasPaused = true
				break
			}
		}
		if !hasPaused {
			statusField.Values = append(statusField.Values, "paused")
			if err := app.Save(collection); err != nil {
				return fmt.Errorf("failed to add paused status to subscriptions: %w", err)
			}
			log.Println("migrated: added paused status to subscriptions.status select")
		}
	}

	// Add paused_at field if not present
	if collection.Fields.GetByName("paused_at") == nil {
		collection.Fields.Add(&core.DateField{
			Name:     "paused_at",
			Required: false,
			Help:     "When the subscription was paused (C3.3).",
		})
		if err := app.Save(collection); err != nil {
			return fmt.Errorf("failed to add paused_at to subscriptions: %w", err)
		}
		log.Println("migrated: added paused_at field to subscriptions")
	}

	// Add paused_until field if not present
	if collection.Fields.GetByName("paused_until") == nil {
		collection.Fields.Add(&core.DateField{
			Name:     "paused_until",
			Required: false,
			Help:     "When the pause expires and billing resumes (C3.3).",
		})
		if err := app.Save(collection); err != nil {
			return fmt.Errorf("failed to add paused_until to subscriptions: %w", err)
		}
		log.Println("migrated: added paused_until field to subscriptions")
	}

	return nil
}

// ensureTenantMachinesHardwareFingerprint adds the hardware_fingerprint text field
// to tenant_machines for machine attestation (ADR #58 §2.4). Idempotent.
func ensureTenantMachinesHardwareFingerprint(app core.App) error {
	collection, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		// Fail closed like every sibling ensure: boot imports the
		// schema first, so a missing tenant_machines here means a
		// half-provisioned volume, and silently skipping would leave
		// attestation without its fingerprint field.
		return fmt.Errorf("tenant_machines collection not found: %w", err)
	}
	if collection.Fields.GetByName("hardware_fingerprint") != nil {
		return nil // already exists
	}
	collection.Fields.Add(&core.TextField{
		Name: "hardware_fingerprint",
		Max:  128,
		Help: "Hardware-bound fingerprint (hw_<64hex>) bound during activation/heartbeat.",
	})
	if err := app.Save(collection); err != nil {
		return fmt.Errorf("failed to add hardware_fingerprint to tenant_machines: %w", err)
	}
	log.Println("migrated tenant_machines collection: added hardware_fingerprint field")
	return nil
}

// normalizePEM attempts to repair common formatting issues that occur when
// a multi-line PEM key is stored as an environment variable (e.g. in
// Northflank, Docker secrets, or CI/CD variables). It handles:
//   - The entire PEM on a single line (newlines stripped by the platform)
//   - Literal "\\n" escape sequences (double-escaped in JSON/YAML)
//   - Surrounding whitespace and quotes
func normalizePEM(raw string) string {
	// Strip surrounding whitespace.
	raw = strings.TrimSpace(raw)
	// Strip surrounding quotes, then re-trim in case quotes hid whitespace.
	raw = strings.TrimSpace(strings.Trim(raw, "\"'"))

	// Replace literal backslash-n sequences with real newlines.
	raw = strings.ReplaceAll(raw, "\\n", "\n")

	// If the PEM already has newlines in the expected places, return as-is.
	if strings.Contains(raw, "-----\n") || strings.Contains(raw, "-----\r\n") {
		return raw
	}

	// If there are no PEM markers at all, the user may have pasted only
	// the raw base64 body. Wrap it in a PKCS#8 PEM envelope.
	if !strings.Contains(raw, "-----BEGIN") && !strings.Contains(raw, "-----END") {
		return wrapPEM(raw, "PRIVATE KEY")
	}

	// The PEM is on a single line. Find the BEGIN and END marker boundaries.
	// Format: -----BEGIN <TYPE>-----<base64>-----END <TYPE>-----
	// The header line is everything from the first "-----" through the next "-----".
	beginMarker := strings.Index(raw, "-----BEGIN ")
	if beginMarker == -1 {
		return raw // not a recognizable PEM, let pem.Decode fail naturally
	}

	// The header closes with "-----" after the type name.
	// Skip past "-----BEGIN " (11 chars) to find the closing "-----".
	afterType := raw[beginMarker+11:]
	headerClose := strings.Index(afterType, "-----")
	if headerClose == -1 {
		return raw
	}
	headerClose += beginMarker + 11 + 5
	header := raw[beginMarker:headerClose]

	// Find the footer: "-----END " through its closing "-----".
	endMarker := strings.LastIndex(raw, "-----END ")
	if endMarker == -1 || endMarker < headerClose {
		return raw
	}
	afterEndType := raw[endMarker+9:] // skip "-----END "
	footerClose := strings.Index(afterEndType, "-----")
	if footerClose == -1 {
		return raw
	}
	footerClose += endMarker + 9 + 5
	footer := raw[endMarker:footerClose]

	base64data := raw[headerClose:endMarker]

	// Reconstruct with proper line breaks (64-char base64 lines).
	var sb strings.Builder
	sb.WriteString(header)
	sb.WriteByte('\n')
	for i := 0; i < len(base64data); i += 64 {
		end := i + 64
		if end > len(base64data) {
			end = len(base64data)
		}
		sb.WriteString(base64data[i:end])
		sb.WriteByte('\n')
	}
	sb.WriteString(footer)
	sb.WriteByte('\n')
	return sb.String()
}

// wrapPEM wraps raw base64 data in a PEM envelope with the given type label
// and standard 64-character line width.
func wrapPEM(base64data, label string) string {
	var sb strings.Builder
	sb.WriteString("-----BEGIN ")
	sb.WriteString(label)
	sb.WriteString("-----\n")
	for i := 0; i < len(base64data); i += 64 {
		end := i + 64
		if end > len(base64data) {
			end = len(base64data)
		}
		sb.WriteString(base64data[i:end])
		sb.WriteByte('\n')
	}
	sb.WriteString("-----END ")
	sb.WriteString(label)
	sb.WriteString("-----\n")
	return sb.String()
}

// safePrefix returns the first n bytes of s, escaping non-printable chars
// for safe inclusion in log messages.
//
// The byte budget never splits a rune, and anything that is not graphic
// text is neutralised, mirroring the mask.go log masks: CR/LF become the
// literal escapes (so a reason stays readable), while other control
// runes, the U+2028/U+2029 line/paragraph separators, Cf format runes
// such as bidi overrides and zero-width spaces, and invalid UTF-8 bytes
// become "?". Escaping only LF left all of those verbatim in the log
// stream, where CR overwrites the rendered line and the separators and
// format runes can forge or reorder log text.
func safePrefix(s string, n int) string {
	if n <= 0 {
		return ""
	}
	var b strings.Builder
	for len(s) > 0 {
		c, size := utf8.DecodeRuneInString(s)
		if size > n {
			break
		}
		n -= size
		s = s[size:]
		switch {
		case c == '\n':
			b.WriteString(`\n`)
		case c == '\r':
			b.WriteString(`\r`)
		case c == utf8.RuneError && size == 1:
			// A size-1 RuneError is an invalid byte, not an encoded
			// U+FFFD (which is graphic and passes through below).
			b.WriteByte('?')
		case !unicode.IsGraphic(c):
			b.WriteByte('?')
		default:
			b.WriteRune(c)
		}
	}
	return b.String()
}

// SubscriptionPayload is the JSON structure signed by the license server.
// This is the payload the POS stores locally and verifies against the
// embedded public key. Must stay in sync with Rust SignedSubscriptionPayload
// in crates/kasirmu-core/src/license_verification.rs.
type SubscriptionPayload struct {
	TenantID string `json:"tenant_id"`
	TierKey  string `json:"tier_key"`
	Status   string `json:"status"`
	// MaxLocations is the primary quota field (1g Store → Location wire
	// rename, todo-global-saas-1.md); new clients parse this name.
	MaxLocations int `json:"max_locations"`
	// MaxStores is the pre-rename wire name, kept for the client rotation
	// window. signSubscription forces it to mirror MaxLocations, so old
	// clients — which parse only max_stores and default to 0 when it is
	// absent — keep seeing the correct quota. PocketBase storage keeps the
	// historical max_stores field name; only the wire is renamed.
	MaxStores       int      `json:"max_stores"`
	MaxPOSInstances int      `json:"max_pos_instances"`
	AllowedTypes    []string `json:"allowed_types"`
	StartsAt        string   `json:"starts_at"`
	ExpiresAt       string   `json:"expires_at"`
	GraceUntil      string   `json:"grace_until"`
	IssuedAt        string   `json:"issued_at"`
	// IsTrial and TrialEndsAt publish trial state to the client
	// (entitlements consolidation Phase C, todo-global-saas-2.md). Additive
	// only — no existing field was renamed or removed, and both are omitted
	// unless this subscription period actually IS a trial, so a payload
	// signed before this change and a paid payload read identically: the
	// client needs no dual-read. trial_ends_at is RFC3339 and is the trial's
	// own end (the segmented-trial expiry), not the tier's billing expiry.
	//
	// Only the activation path can set them: is_trial lives on license_keys,
	// and the subscriptions rows the webhook/renew/resume re-sign paths read
	// have no such field (Phase C is deliberately JSON-only, no schema
	// migration). Those paths therefore emit no trial fields, which is the
	// correct answer — a period produced by a paid re-sign is not a trial.
	IsTrial     bool   `json:"is_trial,omitempty"`
	TrialEndsAt string `json:"trial_ends_at,omitempty"`
	// Features is the Phase D wire block: an explicit per-feature server
	// instruction keyed by the client's canonical feature key — the
	// AvailabilityFeature wire names such as "supports_analytics", NOT a
	// shortened "analytics". Semantics: an absent key leaves the tier's own
	// answer in place, false withholds even where the tier would allow, and
	// true grants beyond tier. omitempty, so a payload carrying no grants
	// marshals byte-identically to a pre-Phase-D one.
	//
	// AUTHORING IS DELIBERATELY NOT THIS SLICE (owed D2): neither
	// license_keys nor subscriptions has a field to flow this from, so no
	// build site sets it today and no payload emitted by the current server
	// actually carries the block. The wire field is the deliverable — a
	// payload CAN carry it, and the client already honours it.
	Features map[string]bool `json:"features,omitempty"`
}

// signDetached signs arbitrary bytes with the license RSA-2048 key using
// PKCS1v15/SHA-256 and returns the base64 signature. Origin attestation
// (ADR #55) needs the same primitive the subscription payloads use, and one
// implementation of a signing primitive is the point.
func signDetached(payload []byte) (string, error) {
	hash := sha256.Sum256(payload)
	sig, err := rsa.SignPKCS1v15(rand.Reader, privateKey, crypto.SHA256, hash[:])
	if err != nil {
		return "", err
	}
	return base64.StdEncoding.EncodeToString(sig), nil
}

// normalizeForSigning applies the field normalization signSubscription
// performs before marshaling, so a caller comparing a freshly built
// payload against an already-signed one compares the signed form, not
// the raw build-site form. The two differ exactly where normalization
// fills a field the build site left unset.
func (sub *SubscriptionPayload) normalizeForSigning() {
	// 1g dual-emit: the legacy wire name always mirrors max_locations,
	// so a build site that forgets to set one field can never emit a
	// divergent (or silently zero) legacy value to un-updated clients.
	sub.MaxStores = sub.MaxLocations
}

// signSubscription marshals the payload to JSON, SHA-256 hashes it,
// and signs it with the RSA-2048 private key using PKCS1v15.
func signSubscription(sub SubscriptionPayload) (payload string, signature string, err error) {
	sub.normalizeForSigning()
	payloadBytes, err := jsonMarshal(sub)
	if err != nil {
		return "", "", err
	}
	signature, err = signDetached(payloadBytes)
	if err != nil {
		return "", "", err
	}
	return string(payloadBytes), signature, nil
}
