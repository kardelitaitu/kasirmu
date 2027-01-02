package main

// Paddle Billing webhook endpoint (Phase 4 of website-plan.md).
//
// Paddle sends subscription lifecycle events to POST /api/v1/paddle/webhook.
// The endpoint verifies the Paddle-Signature header (HMAC-SHA256 over
// "ts:rawBody" with the PADDLE_WEBHOOK_SECRET), dedups by event_id (Paddle
// retries non-2xx responses), then provisions/updates the PocketBase
// records the dashboard and POS depend on:
//
//   - upsert the tenants record by email (created at first purchase)
//   - mint a human-readable license key string (license_keys record)
//   - create/update the RSA-signed subscriptions record
//
// The two "keys" are deliberately distinct (see website-plan.md §7): the
// license key the customer types into the POS (a license_keys record) and
// the RSA-signed subscription payload (signed_payload + signature on
// subscriptions). The webhook generates the first and signs the second.
//
// Env vars:
//
//	PADDLE_ENABLED         (default true) — "false" is the declared
//	                       disabled mode (ID-only beta, G4): boot succeeds
//	                       with no secret/tiers, the webhook answers 503,
//	                       Midtrans is unaffected. Unset stays enabled so
//	                       existing deploys keep the fail-fast gates.
//	PADDLE_WEBHOOK_SECRET  (required when enabled) — HMAC secret
//	PADDLE_PRICE_TIERS     (required when enabled) — comma-separated
//	                       "price_id:tier_key[:bundle_id]" pairs, e.g.
//	                       "pri_01h7...:pro" or "pri_01h7...:plus:restaurant_starter"
//	PADDLE_API_URL         (default https://api.paddle.com) — customer fetch
//	PADDLE_API_KEY         (optional) — server-side API key used to resolve
//	                       the customer email when it isn't in custom_data
//	PADDLE_WEBHOOK_MAX_AGE (default 5m) — replay window for the ts value
//
// The webhook is server-to-server: it does NOT enforce the web CORS
// allowlist (Paddle sends no Origin header) — the signature is the gate.

import (
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// paddleWebhookPath is the route registered in main.go.
const paddleWebhookPath = "/api/v1/paddle/webhook"

// paddleSignatureHeader is the Paddle-Signature request header carrying
// "ts=<unix>;h1=<hex>" (possibly repeated, space-separated, for key
// rotation).
const paddleSignatureHeader = "Paddle-Signature"

// defaultPaddleMaxAge bounds how old a webhook ts may be before replay
// protection rejects it. Overridable with PADDLE_WEBHOOK_MAX_AGE.
const defaultPaddleMaxAge = 5 * time.Minute

// paddleDedupTTL keeps a processed event_id in memory long enough to cover
// Paddle's retry window (24h). A restart forgets it; provisioning is
// idempotent anyway (paddle_sub_id upserts), so a re-delivered event after
// a restart converges instead of duplicating.
const paddleDedupTTL = 24 * time.Hour

// ── Event dedup ──────────────────────────────────────────────────────

// paddleDedupStore remembers processed event_ids so Paddle retries are
// no-ops. Mirrors the otpStore pattern (in-memory, bounded by TTL).
type paddleDedupStore struct {
	mu       sync.Mutex
	events   map[string]time.Time
	inflight map[string]bool
}

var paddleDedup = &paddleDedupStore{events: make(map[string]time.Time), inflight: make(map[string]bool)}

// claim atomically reserves eventID for processing: exactly one of any
// number of concurrent duplicate deliveries wins, the rest are answered
// "duplicate" instead of racing provisioning (two winners could both
// find no license key and mint two). The winner must call remember on
// success or release on failure — release is what lets the provider's
// retry of a 500 re-enter.
func (s *paddleDedupStore) claim(eventID string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := time.Now()
	for id, exp := range s.events {
		if !now.Before(exp) {
			delete(s.events, id)
		}
	}
	if _, done := s.events[eventID]; done || s.inflight[eventID] {
		return false
	}
	if s.inflight == nil {
		s.inflight = make(map[string]bool)
	}
	s.inflight[eventID] = true
	return true
}

// release drops an in-flight claim without recording the event as
// processed (the handler answered 500; the retry must re-enter).
func (s *paddleDedupStore) release(eventID string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.inflight, eventID)
}

// remember records eventID as processed for the dedup TTL. Call it only after
// the event's work has succeeded — never before, or the provider's retry of a
// failed delivery is rejected as a duplicate.
func (s *paddleDedupStore) remember(eventID string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.inflight, eventID)
	s.events[eventID] = time.Now().Add(paddleDedupTTL)
}

// resetPaddleDedup clears the dedup map (test hook, mirroring
// resetRateLimiters).
func resetPaddleDedup() {
	paddleDedup.mu.Lock()
	defer paddleDedup.mu.Unlock()
	paddleDedup.events = make(map[string]time.Time)
	paddleDedup.inflight = make(map[string]bool)
}

// ── Payload types ────────────────────────────────────────────────────

// paddleEvent is the envelope Paddle sends for every webhook. Data is kept
// raw so the handler can dispatch without decoding fields it doesn't need.
type paddleEvent struct {
	EventID   string          `json:"event_id"`
	EventType string          `json:"event_type"`
	Data      json.RawMessage `json:"data"`
}

// paddleSubscription is the subset of the Paddle Billing subscription
// entity the provisioning logic needs. All times are RFC 3339 strings.
//
// custom_data echoes back what the website's checkout (paddle.ts
// Paddle.Checkout.open) embedded at purchase — the register-first account
// email plus the optional C3.2 vertical bundle:
//
//	custom_data.email  = buyer email (register-first, the webhook upserts
//	                     the tenant by it — same as Midtrans's
//	                     custom_field2)
//	custom_data.bundle = bundle_id (C3.2 vertical bundles — cross-checked
//	                     against the price map, never trusted alone)
//
// The signup vertical is NOT carried here (trial segmentation is a
// desktop-activation concern — see trial_vertical in activate.go), and
// custom_data.phone may be present when the Paddle checkout collects it
// (backfilled onto the tenant when non-empty).
type paddleSubscription struct {
	ID         string            `json:"id"`
	Status     string            `json:"status"`
	CustomerID string            `json:"customer_id"`
	CustomData map[string]string `json:"custom_data"`
	Customer   *paddleCustomer   `json:"customer"`
	Items      []struct {
		Price struct {
			ID        string `json:"id"`
			ProductID string `json:"product_id"`
		} `json:"price"`
		Quantity int `json:"quantity"`
	} `json:"items"`
	CurrentBillingPeriod *struct {
		StartsAt string `json:"starts_at"`
		EndsAt   string `json:"ends_at"`
	} `json:"current_billing_period"`
	BillingCycle *struct {
		Interval  string `json:"interval"`
		Frequency int    `json:"frequency"`
	} `json:"billing_cycle"`
	ScheduledChange *struct {
		EffectiveAt string `json:"effective_at"`
		Status      string `json:"status"`
	} `json:"scheduled_change"`
	CreatedAt string `json:"created_at"`
}

// paddleCustomer is only populated on payloads that embed the customer
// entity (not the subscription default — most events carry customer_id
// only and require the API fetch below).
type paddleCustomer struct {
	ID    string `json:"id"`
	Email string `json:"email"`
}

// ── Signature verification ───────────────────────────────────────────

// paddleWebhookSecret returns the configured HMAC secret, or "" when
// PADDLE_WEBHOOK_SECRET is unset (the endpoint then answers 503).
func paddleWebhookSecret() string {
	return strings.TrimSpace(os.Getenv("PADDLE_WEBHOOK_SECRET"))
}

// Bounds for the PADDLE_WEBHOOK_MAX_AGE override. Below the floor the
// window rejects legitimate deliveries: the delta check in
// verifyPaddleSignature compares whole seconds, so a sub-second value
// (a 5ms typo for 5m) truncates to a zero window and every signed
// webhook fails, and a paid licence is never minted. Above the ceiling
// the replay window stretches far past the in-memory dedup TTL
// (paddleDedupTTL), so a captured signed event stays replayable across
// restarts. Mirrors the login-lockout env bounds in login_lockout.go.
const (
	minPaddleMaxAge = 1 * time.Minute
	maxPaddleMaxAge = 1 * time.Hour
)

// paddleMaxAge returns the replay window (PADDLE_WEBHOOK_MAX_AGE, default
// 5 minutes). Unset, unparseable, or out-of-bounds values fall back to
// the default.
func paddleMaxAge() time.Duration {
	v := strings.TrimSpace(os.Getenv("PADDLE_WEBHOOK_MAX_AGE"))
	if v == "" {
		return defaultPaddleMaxAge
	}
	d, err := time.ParseDuration(v)
	if err == nil && (d < minPaddleMaxAge || d > maxPaddleMaxAge) {
		err = fmt.Errorf("must be between %v and %v, got %v", minPaddleMaxAge, maxPaddleMaxAge, d)
	}
	if err != nil {
		log.Printf("paddle webhook: invalid PADDLE_WEBHOOK_MAX_AGE=%q (using default %v): %v",
			v, defaultPaddleMaxAge, err)
		return defaultPaddleMaxAge
	}
	return d
}

// verifyPaddleSignature checks the Paddle-Signature header against the
// raw request body. Header format: "ts=<unix>;h1=<hex>" with additional
// signature groups space-separated (Paddle emits one group per secret
// during key rotation). Each group is verified independently: a single
// matching (ts, h1) pair within the replay window validates the request.
func verifyPaddleSignature(header string, rawBody []byte, secret string) bool {
	if header == "" || secret == "" {
		return false
	}
	now := time.Now().Unix()
	maxAge := paddleMaxAge()

	for _, group := range strings.Fields(header) {
		var ts string
		var h1s []string
		for _, pair := range strings.Split(group, ";") {
			k, v, ok := strings.Cut(pair, "=")
			if !ok {
				continue
			}
			switch k {
			case "ts":
				ts = v
			case "h1":
				h1s = append(h1s, v)
			}
		}
		if ts == "" || len(h1s) == 0 {
			continue
		}
		tsInt, err := strconv.ParseInt(ts, 10, 64)
		if err != nil {
			continue
		}
		// Replay window: reject timestamps too far in the past (or future).
		delta := now - tsInt
		if delta < 0 {
			delta = -delta
		}
		if delta > int64(maxAge.Seconds()) {
			continue
		}
		signed := ts + ":" + string(rawBody)
		mac := hmac.New(sha256.New, []byte(secret))
		mac.Write([]byte(signed))
		expected := hex.EncodeToString(mac.Sum(nil))
		for _, h1 := range h1s {
			if len(h1) == len(expected) &&
				subtle.ConstantTimeCompare([]byte(h1), []byte(expected)) == 1 {
				return true
			}
		}
	}
	return false
}

// ── Email resolution ─────────────────────────────────────────────────

// fetchPaddleCustomer is a package-level var so tests can stub the Paddle
// API call. Production impl: fetchPaddleCustomerHTTP.
var fetchPaddleCustomer = fetchPaddleCustomerHTTP

// paddleCustomerTimeout bounds the outgoing customer fetch so a hung
// Paddle API cannot hold the webhook handler goroutine indefinitely.
// A var so tests can shrink it.
var paddleCustomerTimeout = 10 * time.Second

// paddleAPIBaseURL returns the Paddle API base (default production).
// An env value outside the Paddle host allowlist (see env_url.go) is
// refused: the fetch carries the Paddle API key and its answer decides
// which email a paid subscription is provisioned to. Loopback is
// accepted for test stubs.
func paddleAPIBaseURL() (string, bool) {
	u := strings.TrimSpace(os.Getenv("PADDLE_API_URL"))
	if u == "" {
		return "https://api.paddle.com", true
	}
	return validatedVendorBaseURL(u, "api.paddle.com", "sandbox-api.paddle.com")
}

// fetchPaddleCustomerHTTP resolves a customer's email from the Paddle
// Billing API (GET /customers/{id}) using PADDLE_API_KEY. Returns "" when
// the API key is unset, the customer is not found, or the call fails.
func fetchPaddleCustomerHTTP(customerID string) string {
	apiKey := strings.TrimSpace(os.Getenv("PADDLE_API_KEY"))
	if apiKey == "" || customerID == "" {
		return ""
	}
	base, ok := paddleAPIBaseURL()
	if !ok {
		// Refused env base (see paddleAPIBaseURL): resolve no email
		// rather than send the API key to an unlisted origin.
		log.Printf("paddle webhook: PADDLE_API_URL is not an allowed Paddle API base URL; customer fetch skipped for %q", customerID)
		return ""
	}
	req, err := http.NewRequest(http.MethodGet, base+"/customers/"+url.PathEscape(customerID), nil)
	if err != nil {
		log.Printf("paddle webhook: customer fetch request build failed for %q: %v", customerID, err)
		return ""
	}
	req.Header.Set("Authorization", "Bearer "+apiKey)
	// Never follow redirects, and bound the call: the request carries
	// the Paddle API key and the answer decides which email a paid
	// subscription is provisioned to, so a redirect would let whatever
	// origin the Location header names mint that email (Go retains
	// Authorization on same-domain/subdomain redirects), and a hung
	// API would hold the webhook handler goroutine indefinitely. The
	// Paddle API is a fixed address; a redirect surfaces below as its
	// 3xx status and resolves no email.
	client := outboundClient(paddleCustomerTimeout)
	resp, err := client.Do(req)
	if err != nil {
		log.Printf("paddle webhook: customer fetch failed for %q: %v", customerID, err)
		return ""
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		log.Printf("paddle webhook: customer fetch %s -> %d for %q", base, resp.StatusCode, customerID)
		return ""
	}
	var out struct {
		Data paddleCustomer `json:"data"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 64*1024)).Decode(&out); err != nil {
		log.Printf("paddle webhook: customer fetch decode failed for %q: %v", customerID, err)
		return ""
	}
	return strings.TrimSpace(strings.ToLower(out.Data.Email))
}

// resolvePaddleEmail finds the customer email for a subscription event:
// custom_data.email (set at checkout) → embedded customer entity (defensive)
// → Paddle API fetch. Returns "" when unresolvable.
func resolvePaddleEmail(sub *paddleSubscription) string {
	if e := strings.TrimSpace(strings.ToLower(sub.CustomData["email"])); e != "" {
		return e
	}
	if sub.Customer != nil {
		if e := strings.TrimSpace(strings.ToLower(sub.Customer.Email)); e != "" {
			return e
		}
	}
	if e := strings.TrimSpace(strings.ToLower(fetchPaddleCustomer(sub.CustomerID))); e != "" {
		return e
	}
	return ""
}

// ── Tier mapping ─────────────────────────────────────────────────────

// paddlePriceTiers parses PADDLE_PRICE_TIERS
// ("pri_x:pro:year,pri_y:premium:month[:bundle_id]") into a
// price→"tier:period:bundle" map. The period ("month" or "year") is the
// billing cycle the price represents — the webhook cross-checks it
// against the subscription's billing_cycle.interval so a tampered
// interval can't drift the expiry cadence (mirroring the Midtrans
// custom_field3 period cross-check). The optional bundle_id (C3.2)
// marks a vertical-bundle price: the buyer pays for the tier PLUS the
// bundle, so the webhook mints with tierQuotas(tier, bundle).
//
// Backward compatibility: entries with only 2 parts (price_id:tier_key)
// default period to "year" — the legacy format before the period
// cross-check shipped.
//
// Returns an error for an unset or malformed value so the boot gate
// (verifyPaddleConfig) fails fast instead of letting every subscription
// event 500 during provisioning.
func paddlePriceTiers() (map[string]string, error) {
	v := strings.TrimSpace(os.Getenv("PADDLE_PRICE_TIERS"))
	if v == "" {
		return nil, fmt.Errorf("PADDLE_PRICE_TIERS is required — without it every subscription webhook fails provisioning with 500; set it to comma-separated price_id:tier_key:period[:bundle_id] pairs, e.g. pri_01h7abc123:pro:year or pri_01h7xyz789:plus:month:restaurant_starter")
	}
	m := make(map[string]string)
	for _, pair := range strings.Split(v, ",") {
		parts := strings.Split(strings.TrimSpace(pair), ":")
		if len(parts) < 2 || len(parts) > 4 {
			return nil, fmt.Errorf("PADDLE_PRICE_TIERS has a malformed entry %q — expected price_id:tier_key:period[:bundle_id] pairs, e.g. pri_01h7abc123:pro:year", strings.TrimSpace(pair))
		}
		k := strings.TrimSpace(parts[0])
		tier := strings.TrimSpace(parts[1])
		if k == "" || tier == "" {
			return nil, fmt.Errorf("PADDLE_PRICE_TIERS has a malformed entry %q — expected price_id:tier_key:period[:bundle_id] pairs", strings.TrimSpace(pair))
		}
		// The catalogued pro_… ids are PRODUCT ids. A map keyed by them
		// boots green and provisions nothing, because webhooks report
		// pri_… price ids. Reject non-price keys (and website
		// placeholders) at parse time so the misconfiguration is loud
		// at boot, not silent at first purchase.
		if !strings.HasPrefix(k, "pri_") || strings.HasPrefix(k, "pri_placeholder") {
			return nil, fmt.Errorf("PADDLE_PRICE_TIERS entry %q does not start with a real pri_ price id — pro_… values are product ids; copy price ids from Paddle Catalog → Products → Prices", strings.TrimSpace(pair))
		}
		// Period defaults to "year" for backward-compatible 2-part entries.
		period := "year"
		if len(parts) >= 3 && strings.TrimSpace(parts[2]) != "" {
			period = strings.TrimSpace(parts[2])
		}
		bundle := ""
		if len(parts) == 4 {
			bundle = normalizeBundleID(parts[3])
			if bundle == "" {
				return nil, fmt.Errorf("PADDLE_PRICE_TIERS entry %q has an unknown bundle_id %q — recognized bundles: restaurant_starter", strings.TrimSpace(pair), strings.TrimSpace(parts[3]))
			}
		}
		if !knownTierKey(tier) || !knownBillingPeriod(period) {
			return nil, fmt.Errorf("PADDLE_PRICE_TIERS entry %q has unknown tier %q or period %q — tiers: free/plus/pro/premium/enterprise, periods: month/year", strings.TrimSpace(pair), tier, period)
		}
		if _, dup := m[k]; dup {
			return nil, fmt.Errorf("PADDLE_PRICE_TIERS has duplicate price id %q — one price maps to exactly one tier", k)
		}
		m[k] = tier + ":" + period + ":" + bundle
	}
	return m, nil
}

// paddleTierForPrice maps a Paddle price id to (tier, period, bundle) via
// PADDLE_PRICE_TIERS. Returns ("", "", "", false) when the price is not in
// the map — the handler then answers 500 so Paddle retries until the
// operator fixes the map. Env is re-read per call so a redeploy can fix it.
func paddleTierForPrice(priceID string) (string, string, string, bool) {
	if priceID == "" {
		return "", "", "", false
	}
	m, err := paddlePriceTiers()
	if err != nil {
		return "", "", "", false
	}
	entry, ok := m[priceID]
	if !ok {
		return "", "", "", false
	}
	tier, rest, _ := strings.Cut(entry, ":")
	period, bundle, _ := strings.Cut(rest, ":")
	return tier, period, bundle, true
}

// paddleEnabled parses PADDLE_ENABLED. Unset/blank means enabled —
// existing deploys provisioned real pri_ ids and must keep the
// fail-fast gates without a new env var. Explicit false/0/no is the
// declared disabled mode. Anything else is an operator typo and
// returns an error so boot fails instead of guessing.
func paddleEnabled() (bool, error) {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("PADDLE_ENABLED"))) {
	case "", "true", "1", "yes":
		return true, nil
	case "false", "0", "no":
		return false, nil
	default:
		return false, fmt.Errorf("PADDLE_ENABLED=%q is not a boolean — set it to true (Paddle live, secret + real pri_ tiers required) or false (declared disabled mode, ID-only beta)", os.Getenv("PADDLE_ENABLED"))
	}
}

// verifyPaddleConfig is the boot-time webhook gate (called from main
// before the server starts serving). It fails fast when the Paddle
// webhook is configured to answer 503/500 on every event instead of
// provisioning purchases:
//
//   - PADDLE_WEBHOOK_SECRET unset → hard error: every event answers 503
//     and Paddle retries forever.
//   - PADDLE_PRICE_TIERS unset or malformed → hard error: every
//     subscription event 500s during provisioning.
//
// Both values are still read per-request afterwards, so a redeploy with
// fixed env is enough to recover.
func verifyPaddleConfig() error {
	enabled, err := paddleEnabled()
	if err != nil {
		return err
	}
	if !enabled {
		// Declared disabled: no secret/tiers required. A tier map that
		// IS set must still parse — a malformed map is a typo that
		// would otherwise ride silently to enablement day.
		if strings.TrimSpace(os.Getenv("PADDLE_PRICE_TIERS")) != "" {
			if _, err := paddlePriceTiers(); err != nil {
				return err
			}
		}
		log.Printf("Paddle disabled (PADDLE_ENABLED=false): webhook answers 503, Midtrans unaffected")
		return nil
	}
	if paddleWebhookSecret() == "" {
		return fmt.Errorf("PADDLE_WEBHOOK_SECRET is required — without it every Paddle webhook answers 503 and Paddle retries forever; set it to the endpoint secret from Paddle → Developer tools → Notifications → Edit destination")
	}
	m, err := paddlePriceTiers()
	if err != nil {
		return err
	}
	log.Printf("Paddle webhook config verified: %d price→tier mapping(s)", len(m))
	return nil
}

// tierQuotas returns the subscription quota block for a tier, mirroring
// the plan's product table and maxMachinesForTier semantics. 0 = unlimited.
// bundle is an optional vertical-bundle id (subscription-tiers.md §3,
// C3.2): "restaurant_starter" unlocks the kds workspace type at the Plus
// tier (bundles are Plus+ per §3 — Pro+ already includes kds, so a bundle
// only ever widens Plus). Webhook minting passes the bundle from the
// checkout when the website leg ships; activation passes the request's
// normalized bundle_id.
//
// The warehouse workspace is PREMIUM AND UP (owner ruling 2026-09-29 — the
// change the website's pricing table publishes as 0/0/0/Unlimited/Unlimited),
// so the type is absent from every list below Premium, including Pro's. That
// is why the workspace set is split in two rather than one shared `all`: Pro
// carries everything EXCEPT warehouse, Premium and Enterprise carry
// everything.
//
// There is no `maxWarehouses` field on the wire at all: the client enforces
// the warehouse count itself (`SubscriptionTier::max_warehouses()`, plus
// `allows_workspace_type` for the type). This function's `allowedTypes` is the
// server's declaration, and the client now overrides it below Premium.
func tierQuotas(tier, bundle string) (maxStores, maxPOSInstances int, allowedTypes []string) {
	// Pro and up: every workspace type except the warehouse.
	proTypes := []string{"restaurant-pos", "store-pos", "inventory", "admin", "kds"}
	// Premium and up: the same set plus the warehouse workspace.
	premiumTypes := []string{"restaurant-pos", "store-pos", "inventory", "warehouse", "admin", "kds"}
	switch tier {
	case "enterprise":
		return 0, 0, premiumTypes // unlimited stores/instances, all workspace types
	case "premium":
		// C4.2: Premium allows up to 5 stores self-serve; >5 requires
		// Enterprise contract. Unlimited instances and all workspace types.
		return 5, 0, premiumTypes
	case "pro":
		// 2 stores, 5 registers/store, kds included; warehouse is Premium+.
		return 2, 5, proTypes
	case "plus":
		// 1 store, 2 registers/store, no kds (§3 Workspace Types — kds is Pro+)
		// and no warehouse (Premium+, 2026-09-29).
		types := []string{"restaurant-pos", "store-pos", "admin", "inventory"}
		if bundle == "restaurant_starter" {
			types = append(types, "kds")
		}
		return 1, 2, types
	case "free":
		return 1, 1, []string{"restaurant-pos", "store-pos", "admin"}
	default:
		return 1, 1, []string{"restaurant-pos", "store-pos", "admin"}
	}
}

// knownTierKey reports whether tier is a tier the quota/expiry tables
// actually define. Price-map entries naming anything else are operator
// typos: tierQuotas/calculateExpiry would silently default them to
// free-ish quotas with a 1-year expiry, minting a licence nobody sold.
func knownTierKey(tier string) bool {
	switch tier {
	case "free", "plus", "pro", "premium", "enterprise":
		return true
	}
	return false
}

// knownBillingPeriod reports whether period is a plan period the
// expiry logic understands (month/year — the price-map vocabulary).
func knownBillingPeriod(period string) bool {
	return period == "month" || period == "year"
}

// ── License key minting ──────────────────────────────────────────────

// licenseKeyAlphabet excludes confusable characters (0/O, 1/I) so a key
// typed by hand is unambiguous.
const licenseKeyAlphabet = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"

// generateLicenseKey returns a human-readable key in the form
// OZ-<TIER>-XXXX-XXXX-XXXX-XXXX using crypto/rand. The TIER segment is
// uppercased; uniqueness is enforced by the license_keys unique index.
func generateLicenseKey(tier string) (string, error) {
	b := make([]byte, 16)
	if _, err := rand.Read(b); err != nil {
		return "", fmt.Errorf("crypto/rand.Read failed: %w", err)
	}
	alphabet := []byte(licenseKeyAlphabet)
	var sb strings.Builder
	sb.WriteString("OZ-")
	sb.WriteString(strings.ToUpper(tier))
	for i := 0; i < 16; i++ {
		if i%4 == 0 {
			sb.WriteByte('-')
		}
		sb.WriteByte(alphabet[int(b[i])%len(alphabet)])
	}
	return sb.String(), nil
}

// ── Status mapping ───────────────────────────────────────────────────

// mapPaddleStatus converts a Paddle Billing subscription status to the
// local subscriptions.status vocabulary. Returns ("", false) for statuses
// the handler should not persist.
func mapPaddleStatus(paddle string) (string, bool) {
	switch paddle {
	case "active", "trialing":
		return "active", true
	case "past_due":
		// Renewal payment failed: downgrade to grace (mirroring the
		// Midtrans failed-charge path) so a subscription.updated still
		// reporting past_due can never reactivate entitlement. Access
		// continues only until grace_until; a successful retry arrives
		// as subscription.updated/resumed with status active.
		return "grace_period", true
	case "paused":
		// Deliberately paused — treat as grace so existing activations
		// keep working through the paid period while no new value accrues.
		return "grace_period", true
	case "canceled":
		return "grace_period", true
	default:
		return "", false
	}
}

// ── Receipt email ────────────────────────────────────────────────────

// sendReceiptEmail is a package-level var so tests can stub delivery
// (mirrors sendOTPEmail in web_otp.go). Production impl: net/smtp.
var sendReceiptEmail = sendReceiptEmailSMTP

// sendReceiptEmailSMTP emails the customer their license key after a
// successful Paddle purchase, using the same OZ_SMTP_* config as the OTP
// sender. Non-fatal at the call site: provisioning must not fail because
// email delivery hiccuped (the key is also visible in the dashboard).
func sendReceiptEmailSMTP(to, licenseKey, tier, expiresAt string) error {
	host := strings.TrimSpace(os.Getenv("OZ_SMTP_HOST"))
	if host == "" {
		return fmt.Errorf("OZ_SMTP_HOST is not configured")
	}
	port := strings.TrimSpace(os.Getenv("OZ_SMTP_PORT"))
	if port == "" {
		port = "587"
	}
	user := os.Getenv("OZ_SMTP_USER")
	password := os.Getenv("OZ_SMTP_PASSWORD")
	from := strings.TrimSpace(os.Getenv("OZ_SMTP_FROM"))
	if from == "" {
		from = "no-reply@kasir.mu"
	}

	msg := buildReceiptEmail(from, to, licenseKey, tier, expiresAt)
	return sendMailSMTP(host, port, user, password, from, []string{to}, msg)
}

// buildReceiptEmail renders the plain-text license-key receipt email
// (RFC 5322 message bytes).
func buildReceiptEmail(from, to, licenseKey, tier, expiresAt string) []byte {
	subject := "Your kasir.mu license key"
	body := fmt.Sprintf(
		"Thank you for purchasing kasir.mu %s!\n\n"+
			"Your license key is:\n\n%s\n\n"+
			"It is valid until %s. Activate it in the kasir.mu desktop app "+
			"(Settings → License) with the email address you used to purchase.\n\n"+
			"You can also view your subscription at any time from the account page on our website.\n",
		tier, licenseKey, expiresAt)

	var sb strings.Builder
	fmt.Fprintf(&sb, "From: kasir.mu <%s>\r\n", from)
	fmt.Fprintf(&sb, "To: %s\r\n", to)
	fmt.Fprintf(&sb, "Subject: %s\r\n", subject)
	sb.WriteString("MIME-Version: 1.0\r\n")
	sb.WriteString("Content-Type: text/plain; charset=utf-8\r\n")
	fmt.Fprintf(&sb, "Date: %s\r\n", time.Now().UTC().Format(time.RFC1123Z))
	sb.WriteString("\r\n")
	sb.WriteString(body)
	return []byte(sb.String())
}

// ── Handler ──────────────────────────────────────────────────────────

// handlePaddleWebhook implements POST /api/v1/paddle/webhook.
//
// Response contract (Paddle retries non-2xx):
//
//   - 401: missing/tampered signature or stale ts (never disclose why)
//   - 503: Paddle disabled (PADDLE_ENABLED=false) or secret not configured
//   - 400: malformed JSON, missing event_id, or missing subscription id
//   - 500: provisioning failure (unmapped price, unresolvable email, DB
//     error) — Paddle retries until the operator fixes the config
//   - 200: processed (or deliberately acknowledged + logged)
func handlePaddleWebhook(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// Cap the body: Paddle subscription entities can be a few tens of
		// KB, but an oversized payload must not pin memory (mirrors the
		// other handlers' MaxBytesReader caps).
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 256*1024)
		rawBody, err := io.ReadAll(e.Request.Body)
		if err != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "failed to read body"})
		}

		if enabled, err := paddleEnabled(); err != nil || !enabled {
			log.Printf("paddle webhook: Paddle is disabled (PADDLE_ENABLED)")
			return e.JSON(http.StatusServiceUnavailable, map[string]any{
				"error": "paddle is disabled",
			})
		}
		secret := paddleWebhookSecret()
		if secret == "" {
			log.Printf("paddle webhook: PADDLE_WEBHOOK_SECRET not configured")
			return e.JSON(http.StatusServiceUnavailable, map[string]any{
				"error": "paddle webhook is not configured",
			})
		}
		if !verifyPaddleSignature(e.Request.Header.Get(paddleSignatureHeader), rawBody, secret) {
			log.Printf("paddle webhook: invalid signature (len=%d)", len(rawBody))
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "invalid signature",
			})
		}

		var ev paddleEvent
		if err := json.Unmarshal(rawBody, &ev); err != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "malformed JSON"})
		}
		if ev.EventID == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "missing event_id"})
		}
		// Replay protection: a duplicated event (Paddle retry) is a
		// no-op, and concurrent duplicates race for one claim so only
		// one delivery provisions.
		if !paddleDedup.claim(ev.EventID) {
			log.Printf("paddle webhook: duplicate event_id=%s (%s) ignored", ev.EventID, ev.EventType)
			return e.JSON(http.StatusOK, map[string]any{"status": "duplicate"})
		}

		// acknowledge records the event as processed and answers 200. It is the
		// ONLY 200 path that records: a 500 below means the provider will retry,
		// and that retry must re-enter this handler's work, not be answered
		// "duplicate".
		acknowledge := func(payload map[string]any) error {
			paddleDedup.remember(ev.EventID)
			return e.JSON(http.StatusOK, payload)
		}

		release := func() { paddleDedup.release(ev.EventID) }
		// A panic in dispatch must not wedge the claim forever
		// (every later delivery answered "duplicate"); after a
		// successful acknowledge this is a no-op.
		defer release()
		return dispatchPaddleEvent(app, e, ev, acknowledge, release)
	}
}

// dispatchPaddleEvent routes a verified, non-duplicate event to its
// handler. acknowledge is the handler's only recording 200 path; a
// failure answers 500 without recording so Paddle retries.
func dispatchPaddleEvent(app core.App, e *core.RequestEvent, ev paddleEvent, acknowledge func(map[string]any) error, release func()) error {
	switch ev.EventType {
	case "subscription.created", "subscription.activated", "subscription.trialing":
		if err := paddleProvision(app, ev, ev.EventType == "subscription.created"); err != nil {
			log.Printf("paddle webhook: %s failed for event=%s: %v", ev.EventType, ev.EventID, err)
			release()
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "provisioning failed",
			})
		}
		return acknowledge(map[string]any{"status": "ok"})

	case "subscription.updated":
		if err := paddleUpdate(app, ev); err != nil {
			log.Printf("paddle webhook: subscription.updated failed for event=%s: %v", ev.EventID, err)
			release()
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "update failed",
			})
		}
		return acknowledge(map[string]any{"status": "ok"})

	case "subscription.canceled", "subscription.paused", "subscription.past_due":
		if err := paddleSetGrace(app, ev); err != nil {
			log.Printf("paddle webhook: %s failed for event=%s: %v", ev.EventType, ev.EventID, err)
			release()
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "update failed",
			})
		}
		return acknowledge(map[string]any{"status": "ok"})

	case "subscription.resumed":
		if err := paddleResume(app, ev); err != nil {
			log.Printf("paddle webhook: subscription.resumed failed for event=%s: %v", ev.EventID, err)
			release()
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "update failed",
			})
		}
		return acknowledge(map[string]any{"status": "ok"})

	case "transaction.completed", "transaction.payment_failed",
		"transaction.revoked", "transaction.refunded":
		return handlePaddleTransactionEvent(app, e, ev, acknowledge, release)

	case "subscription.payment_refunded":
		// Paddle sends this when a subscription payment is refunded.
		// Downgrade entitlement to grace first (500 on failure so
		// Paddle retries), then record the revenue adjustment.
		if err := paddleDowngradeForSubscriptionRefund(app, ev); err != nil {
			log.Printf("paddle webhook: subscription.payment_refunded downgrade failed for event=%s: %v", ev.EventID, err)
			release()
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "update failed",
			})
		}
		paddleSubscriptionRefundAdjustment(app, ev)
		log.Printf("paddle webhook: %s event=%s acknowledged", ev.EventType, ev.EventID)
		return acknowledge(map[string]any{"status": "ok"})

	default:
		// customer.*, address.*, discount.*, etc. — acknowledge so
		// Paddle doesn't retry events we deliberately don't process.
		log.Printf("paddle webhook: event_type=%s event=%s acknowledged", ev.EventType, ev.EventID)
		return acknowledge(map[string]any{"status": "ok"})
	}
}

// handlePaddleTransactionEvent handles the transaction.* events:
// completed/payment_failed are acknowledged (revenue captured for
// completed), revoked/refunded downgrade entitlement to grace and
// record the revenue adjustment.
func handlePaddleTransactionEvent(app core.App, e *core.RequestEvent, ev paddleEvent, acknowledge func(map[string]any) error, release func()) error {
	switch ev.EventType {
	case "transaction.completed", "transaction.payment_failed":
		// Record revenue for completed transactions (skip payment_failed).
		if ev.EventType == "transaction.completed" {
			paddleCaptureRevenue(app, ev)
		}
		log.Printf("paddle webhook: %s event=%s acknowledged", ev.EventType, ev.EventID)
		return acknowledge(map[string]any{"status": "ok"})

	case "transaction.revoked", "transaction.refunded":
		// A revoked / refunded transaction claws back previously captured
		// gross — downgrade entitlement to grace first (a failure here
		// answers 500 so Paddle retries; both steps are idempotent),
		// then record the adjustment so the dashboard can show it.
		if err := paddleDowngradeForTransaction(app, ev); err != nil {
			log.Printf("paddle webhook: %s downgrade failed for event=%s: %v", ev.EventType, ev.EventID, err)
			release()
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "update failed",
			})
		}
		paddleCaptureAdjustment(app, ev, "refund")
		log.Printf("paddle webhook: %s event=%s acknowledged", ev.EventType, ev.EventID)
		return acknowledge(map[string]any{"status": "ok"})
	default:
		return acknowledge(map[string]any{"status": "ok"})
	}
}

// parsePaddleSubscription decodes the event data as a subscription entity.
func parsePaddleSubscription(ev paddleEvent) (*paddleSubscription, error) {
	var sub paddleSubscription
	if err := json.Unmarshal(ev.Data, &sub); err != nil {
		return nil, fmt.Errorf("failed to decode subscription entity: %w", err)
	}
	if sub.ID == "" {
		return nil, fmt.Errorf("subscription entity has no id")
	}
	return &sub, nil
}

// paddleTransaction is the subset of the Paddle Billing transaction entity
// used to record a revenue event on transaction.completed. Amounts are in
// minor units (cents for USD); currency_code is ISO 4217.
type paddleTransaction struct {
	ID             string `json:"id"`
	Status         string `json:"status"`
	CurrencyCode   string `json:"currency_code"`
	CustomerID     string `json:"customer_id"`
	SubscriptionID string `json:"subscription_id"`
	CreatedAt      string `json:"created_at"`
	Items          []struct {
		Price struct {
			ID        string `json:"id"`
			ProductID string `json:"product_id"`
		} `json:"price"`
		Totals *struct {
			Subtotal int64 `json:"subtotal"`
			Total    int64 `json:"total"`
			Tax      int64 `json:"tax"`
		} `json:"totals"`
	} `json:"items"`
	Totals *struct {
		Subtotal   int64 `json:"subtotal"`
		Total      int64 `json:"total"`
		Tax        int64 `json:"tax"`
		GrandTotal int64 `json:"grand_total"`
	} `json:"totals"`
	CustomData map[string]string `json:"custom_data"`
	Customer   *paddleCustomer   `json:"customer"`
}

// parsePaddleTransaction decodes the event data as a transaction entity.
func parsePaddleTransaction(ev paddleEvent) (*paddleTransaction, error) {
	var txn paddleTransaction
	if err := json.Unmarshal(ev.Data, &txn); err != nil {
		return nil, fmt.Errorf("failed to decode transaction entity: %w", err)
	}
	if txn.ID == "" {
		return nil, fmt.Errorf("transaction entity has no id")
	}
	return &txn, nil
}

// paddleTransactionTotalCents returns the charged amount in minor units
// (grand_total at transaction level, else sum of item totals, else 0).
func paddleTransactionTotalCents(txn *paddleTransaction) int64 {
	if txn.Totals != nil {
		if txn.Totals.GrandTotal > 0 {
			return txn.Totals.GrandTotal
		}
		if txn.Totals.Total > 0 {
			return txn.Totals.Total
		}
	}
	var sum int64
	for _, it := range txn.Items {
		if it.Totals != nil && it.Totals.Total > 0 {
			sum += it.Totals.Total
		}
	}
	return sum
}

// paddleTransactionTier resolves the tier for a transaction from its price
// ids against the PADDLE_PRICE_TIERS map (may be empty for one-off items).
func paddleTransactionTier(txn *paddleTransaction) string {
	tiers, err := paddlePriceTiers()
	if err != nil || len(tiers) == 0 {
		return ""
	}
	for _, it := range txn.Items {
		if val, ok := tiers[it.Price.ID]; ok {
			// Map value is "tier:period:bundle" — split to get the tier.
			parts := strings.SplitN(val, ":", 2)
			if len(parts) >= 1 && parts[0] != "" {
				return parts[0]
			}
		}
	}
	return ""
}

// paddleCaptureRevenue parses a transaction.completed event and records
// the payment as a revenue_events record. Best-effort: failures are logged
// but never returned (the webhook already acknowledged the event).
func paddleCaptureRevenue(app core.App, ev paddleEvent) {
	txn, err := parsePaddleTransaction(ev)
	if err != nil {
		log.Printf("paddle revenue: failed to parse transaction: %v", err)
		return
	}
	if txn.Status != "completed" {
		return
	}
	// Totals are minor units of currency_code (Paddle localizes
	// pricing); only USD may book as USD cents. A non-USD or
	// currency-less transaction records nothing and does not
	// consume the event_id dedup key.
	if cur := strings.ToUpper(strings.TrimSpace(txn.CurrencyCode)); cur != "USD" {
		log.Printf("paddle revenue: refusing non-USD currency %q for transaction=%s event=%s", cur, txn.ID, ev.EventID)
		return
	}
	// Resolve the buyer email (custom_data > customer entity).
	email := ""
	if e := strings.TrimSpace(strings.ToLower(txn.CustomData["email"])); e != "" {
		email = e
	} else if txn.Customer != nil {
		email = strings.TrimSpace(strings.ToLower(txn.Customer.Email))
	}
	if email == "" {
		log.Printf("paddle revenue: no email for transaction=%s", txn.ID)
		return
	}
	tenant, err := app.FindFirstRecordByData("tenants", "email", email)
	if err != nil {
		log.Printf("paddle revenue: tenant not found for email=%s (transaction=%s): %v", maskEmail(email), txn.ID, err)
		return
	}
	// LSE-7: Paddle totals already arrive as USD cents (i64) — pass the
	// minor units straight through instead of converting to float dollars.
	cents := paddleTransactionTotalCents(txn)
	notes := ""
	if txn.SubscriptionID != "" {
		notes = "subscription_id=" + txn.SubscriptionID
	}
	if _, err := saveRevenueEvent(app, revenueEvent{
		Provider:          "paddle",
		EventID:           ev.EventID,
		TenantID:          tenant.Id,
		TierKey:           paddleTransactionTier(txn),
		NativeAmountMinor: cents,
		NativeCurrency:    "USD",
		SubscriptionID:    txn.SubscriptionID,
		Notes:             notes,
	}); err != nil {
		log.Printf("paddle revenue: failed to record event=%s: %v", ev.EventID, err)
	}
}

// paddleCaptureAdjustment records a revoked/refunded Paddle transaction as
// a revenue_adjustments row. Best-effort: failures are logged, never
// returned (the webhook already acknowledged the event).
func paddleCaptureAdjustment(app core.App, ev paddleEvent, kind string) {
	txn, err := parsePaddleTransaction(ev)
	if err != nil {
		log.Printf("paddle adjustment: failed to parse transaction: %v", err)
		return
	}
	if cur := strings.ToUpper(strings.TrimSpace(txn.CurrencyCode)); cur != "USD" {
		log.Printf("paddle adjustment: refusing non-USD currency %q for transaction=%s event=%s", cur, txn.ID, ev.EventID)
		return
	}
	// Resolve the buyer email (custom_data > customer entity).
	email := ""
	if e := strings.TrimSpace(strings.ToLower(txn.CustomData["email"])); e != "" {
		email = e
	} else if txn.Customer != nil {
		email = strings.TrimSpace(strings.ToLower(txn.Customer.Email))
	}
	tenantID := ""
	if email != "" {
		if tenant, terr := app.FindFirstRecordByData("tenants", "email", email); terr == nil && tenant != nil {
			tenantID = tenant.Id
		}
	}
	cents := paddleTransactionTotalCents(txn)
	if cents <= 0 {
		log.Printf("paddle adjustment: no positive total for event=%s", ev.EventID)
		return
	}
	notes := ""
	if txn.SubscriptionID != "" {
		notes = "subscription_id=" + txn.SubscriptionID
	}
	if _, err := saveRevenueAdjustment(app, revenueAdjustment{
		Provider:          "paddle",
		EventID:           ev.EventID,
		TenantID:          tenantID,
		Kind:              kind,
		NativeAmountMinor: cents,
		NativeCurrency:    "USD",
		Notes:             notes,
	}); err != nil {
		log.Printf("paddle adjustment: failed to record event=%s: %v", ev.EventID, err)
	}
}

// paddleSubscriptionRefundItem is one item of the subscription entity
// a subscription.payment_refunded payload carries.
type paddleSubscriptionRefundItem struct {
	Price struct {
		ID string `json:"id"`
	} `json:"price"`
	Quantity int `json:"quantity"`
}

// paddleRefundTierFromItems resolves the tier named by the first item
// whose price id is in the price map (value is "tier:period:bundle" —
// no amount), or "" when no item maps.
func paddleRefundTierFromItems(items []paddleSubscriptionRefundItem) string {
	tiers, terr := paddlePriceTiers()
	if terr != nil {
		return ""
	}
	for _, it := range items {
		if val, ok := tiers[it.Price.ID]; ok {
			parts := strings.SplitN(val, ":", 2)
			if len(parts) >= 1 && parts[0] != "" {
				return parts[0]
			}
		}
	}
	return ""
}

// paddleTierPriceCents is the tier's list price in cents, or 0 when
// the tier has no known price.
func paddleTierPriceCents(tier string) int64 {
	if price, ok := TierPriceUSD[tier]; ok {
		return int64(price * 100)
	}
	return 0
}

// paddleRefundLocalTierCents falls back to the local subscription
// record's tier_key → TierPriceUSD. found reports whether a local
// record exists at all (its tier replaces the payload tier either
// way, exactly as the inline fallback did).
func paddleRefundLocalTierCents(app core.App, paddleSubID string) (tier string, cents int64, found bool) {
	subRec, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", paddleSubID)
	if err != nil {
		return "", 0, false
	}
	tier = subRec.GetString("tier_key")
	return tier, paddleTierPriceCents(tier), true
}

// paddleSubscriptionTenantID is the tenant owning the local
// subscription record, or "" when there is none.
func paddleSubscriptionTenantID(app core.App, paddleSubID string) string {
	if subRec, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", paddleSubID); err == nil && subRec != nil {
		return subRec.GetString("tenant_id")
	}
	return ""
}

// paddleSubscriptionRefundAdjustment handles subscription.payment_refunded:
// the payload is a subscription entity with items, not a transaction, so it
// is parsed separately and the refund amount approximated from the item
// price totals. Best-effort.
func paddleSubscriptionRefundAdjustment(app core.App, ev paddleEvent) {
	var sub struct {
		ID         string                         `json:"id"`
		CustomerID string                         `json:"customer_id"`
		Items      []paddleSubscriptionRefundItem `json:"items"`
	}
	if err := json.Unmarshal(ev.Data, &sub); err != nil || sub.ID == "" {
		log.Printf("paddle adjustment: failed to decode subscription refund payload: %v", err)
		return
	}
	// Sum the item price amounts via the price-map tiers map (value is
	// "tier:period:bundle" — no amount), so fall back to a search of the
	// subscriptions record for the tier price. Simplest robust source: the
	// local subscription record's tier_key → TierPriceUSD.
	tier := paddleRefundTierFromItems(sub.Items)
	cents := paddleTierPriceCents(tier)
	if cents <= 0 {
		// Fall back to the local subscription record.
		if localTier, localCents, found := paddleRefundLocalTierCents(app, sub.ID); found {
			tier, cents = localTier, localCents
		}
	}
	if cents <= 0 {
		log.Printf("paddle adjustment: cannot determine refund amount for subscription=%s", sub.ID)
		return
	}
	tenantID := paddleSubscriptionTenantID(app, sub.ID)
	notes := "subscription_id=" + sub.ID
	if tier != "" {
		notes += " tier=" + tier
	}
	if _, err := saveRevenueAdjustment(app, revenueAdjustment{
		Provider:          "paddle",
		EventID:           ev.EventID,
		TenantID:          tenantID,
		Kind:              "refund",
		NativeAmountMinor: cents,
		NativeCurrency:    "USD",
		Notes:             notes,
	}); err != nil {
		log.Printf("paddle adjustment: failed to record event=%s: %v", ev.EventID, err)
	}
}

// subscriptionTimes resolves starts_at/expires_at from the Paddle payload:
// current_billing_period when present, else a duration from billing_cycle,
// else the tier default. Paddle timestamps are RFC 3339.
func subscriptionTimes(sub *paddleSubscription, tier string) (startsAt, expiresAt string) {
	now := time.Now().UTC()
	startsAt = now.Format(time.RFC3339)
	expiresAt = calculateExpiry(tier).Format(time.RFC3339)

	if sub.CurrentBillingPeriod != nil {
		if sub.CurrentBillingPeriod.StartsAt != "" {
			if t, err := time.Parse(time.RFC3339, sub.CurrentBillingPeriod.StartsAt); err != nil {
				log.Printf("paddle subscription %s: current_billing_period starts_at %q is unparseable; using now as starts_at", sub.ID, sub.CurrentBillingPeriod.StartsAt)
			} else if t.After(now.AddDate(10, 0, 0)) {
				// Same ten-year house bound as the period end
				// below: a far-future start is a dashboard
				// misconfiguration or provider anomaly, not a
				// paid term. Honouring it would persist and
				// re-sign a licence whose validity window is
				// inverted (starts millennia after it expires)
				// and, since the current subscription resolves
				// by latest starts_at, permanently shadow every
				// legitimate later subscription. Keep now as
				// the start and say so.
				log.Printf("paddle subscription %s: current_billing_period starts_at %s exceeds the 10-year term bound; using now as starts_at", sub.ID, sub.CurrentBillingPeriod.StartsAt)
			} else {
				startsAt = t.UTC().Format(time.RFC3339)
			}
		}
		if t, err := time.Parse(time.RFC3339, sub.CurrentBillingPeriod.EndsAt); err == nil {
			// Same ten-year house bound as the billing-cycle
			// frequency below: a period end beyond it is a
			// dashboard misconfiguration or provider anomaly, not
			// a paid term, and honouring it would mint a signed
			// licence expiring millennia out. Keep the tier
			// default expiry and say so.
			if t.After(now.AddDate(10, 0, 0)) {
				log.Printf("paddle subscription %s: current_billing_period ends_at %s exceeds the 10-year term bound; using tier default expiry", sub.ID, sub.CurrentBillingPeriod.EndsAt)
			} else {
				expiresAt = t.UTC().Format(time.RFC3339)
			}
		}
		return startsAt, expiresAt
	}
	if sub.BillingCycle != nil {
		freq := sub.BillingCycle.Frequency
		if freq <= 0 {
			freq = 1
		}
		// The house bound for a granted term is ten years (admin
		// grant: months <= 120, expires_at within 10 years). A cycle
		// beyond it is a dashboard misconfiguration or provider
		// anomaly, not a paid term: honouring it would mint a signed
		// licence expiring millennia out (year x100000 formats as
		// year 102027, not even RFC 3339), and a week frequency large
		// enough to overflow 7*freq wraps the expiry into the past
		// for a paying tenant. Treat it like an unparseable billing
		// period: keep the tier default expiry and say so.
		maxFreq := 120 // month (and the unknown-interval default)
		switch sub.BillingCycle.Interval {
		case "day":
			maxFreq = 3653
		case "week":
			maxFreq = 521
		case "year":
			maxFreq = 10
		}
		if freq > maxFreq {
			log.Printf("paddle subscription %s: billing_cycle %s x%d exceeds the 10-year term bound; using tier default expiry", sub.ID, sub.BillingCycle.Interval, freq)
			return startsAt, expiresAt
		}
		var end time.Time
		switch sub.BillingCycle.Interval {
		case "day":
			end = now.AddDate(0, 0, freq)
		case "week":
			end = now.AddDate(0, 0, 7*freq)
		case "year":
			end = now.AddDate(freq, 0, 0)
		default: // month
			end = now.AddDate(0, freq, 0)
		}
		expiresAt = end.Format(time.RFC3339)
	}
	return startsAt, expiresAt
}

// ── Webhook writer lock discipline ──────────────────────────────────
//
// Webhook handlers save WHOLE license_keys / subscriptions records, so
// computing from an unlocked snapshot overwrites concurrent writers:
// activate/renew/addon-admin hold activationLocks for the key while
// mutating license_keys, and admin/pause/resume/feature-grant paths
// hold tenantLocks for the tenant while mutating subscriptions. A
// racing webhook write reverted a just-activated key to unused, lost
// a paid add-on, or overwrote an admin pause back to grace_period.
// Webhook writers therefore take the same locks, in the same
// tenant -> key order activate/renew use, and re-fetch the row only
// under the lock. The helpers below implement the fetch-to-learn-the-
// lock-identity, lock, re-fetch dance: the first fetch only learns
// which key/tenant to lock on; the record actually mutated is the
// fresh re-fetch. If the identity changed between the two fetches
// (the row was re-pointed at another key/tenant), retry on the new
// identity rather than mutating under the wrong lock.

// lockWebhookLicenseKey locks activationLocks for the key record's
// license key and returns the freshly re-fetched record plus the
// unlock closure. The caller must call unlock exactly once.
func lockWebhookLicenseKey(app core.App, keyRecord *core.Record) (*core.Record, func(), error) {
	for {
		key := keyRecord.GetString("key")
		unlock := activationLocks.lock(key)
		fresh, err := app.FindRecordById("license_keys", keyRecord.Id)
		if err != nil {
			unlock()
			return nil, nil, err
		}
		if fresh.GetString("key") != key {
			unlock()
			keyRecord = fresh
			continue
		}
		return fresh, unlock, nil
	}
}

// lockWebhookSubscription locks tenantLocks for the subscription
// record's tenant and returns the freshly re-fetched record plus the
// unlock closure. The caller must call unlock exactly once. A legacy
// record with no tenant_id locks the empty identity: it still
// serializes against other webhook writers of the same record, and
// there is no tenant-locked writer to race.
func lockWebhookSubscription(app core.App, subRecord *core.Record) (*core.Record, func(), error) {
	for {
		tenantID := subRecord.GetString("tenant_id")
		unlock := tenantLocks.lock(tenantID)
		fresh, err := app.FindRecordById("subscriptions", subRecord.Id)
		if err != nil {
			unlock()
			return nil, nil, err
		}
		if fresh.GetString("tenant_id") != tenantID {
			unlock()
			subRecord = fresh
			continue
		}
		return fresh, unlock, nil
	}
}

// paddleProvisionPricePlan resolves tier (+ bundle) from the first
// item's price id and cross-checks the payload against the price map:
// custom_data.bundle only labels what the price paid for, and the
// billing_cycle.interval must match the price-map period so a tampered
// interval can't drift the expiry cadence.
func paddleProvisionPricePlan(sub *paddleSubscription) (tier, bundle string, err error) {
	// Resolve tier (+ period + bundle) from the first item's price id.
	// The price is authoritative: custom_data.bundle (C3.2) only labels
	// what the price paid for — a buyer claiming a bundle on a plain price
	// is rejected. The billing_cycle.interval is cross-checked against the
	// price-map period so a tampered interval can't drift the expiry
	// cadence (mirroring the Midtrans custom_field3 cross-check).
	if len(sub.Items) == 0 || sub.Items[0].Price.ID == "" {
		return "", "", fmt.Errorf("subscription %s has no priced items", sub.ID)
	}
	priceID := sub.Items[0].Price.ID
	tier, period, bundle, ok := paddleTierForPrice(priceID)
	if !ok {
		return "", "", fmt.Errorf("price %q is not mapped in PADDLE_PRICE_TIERS", priceID)
	}
	if cf := strings.TrimSpace(sub.CustomData["bundle"]); cf != "" && cf != bundle {
		return "", "", fmt.Errorf("custom_data.bundle %q disagrees with price-mapped bundle %q for price %q — rejecting", cf, bundle, priceID)
	}
	// Cross-check the billing cycle interval against the price-map period.
	// A tampered interval (e.g. "year" on a monthly price) would let the
	// subscriptionTimes fallback extend the wrong cadence.
	if sub.BillingCycle != nil && sub.BillingCycle.Interval != "" {
		interval := strings.ToLower(strings.TrimSpace(sub.BillingCycle.Interval))
		// Normalize: Paddle uses "month"/"year" which matches the price map.
		if interval != period {
			return "", "", fmt.Errorf("billing_cycle.interval %q disagrees with price-mapped period %q for price %q — rejecting", interval, period, priceID)
		}
	}

	return tier, bundle, nil
}

// paddleProvision handles subscription.created / activated / trialing:
// upsert tenant by email, mint (or refresh) the license key, and create
// (or update) the RSA-signed subscription. sendReceipt is true only for
// subscription.created, so renewals don't re-email the key.
func paddleProvision(app core.App, ev paddleEvent, sendReceipt bool) error {
	sub, err := parsePaddleSubscription(ev)
	if err != nil {
		return err
	}
	// The snapshot status decides entitlement: a created/activated/
	// trialing event whose status is already canceled/paused/past_due
	// (out-of-order or immediately-failed purchase) must not mint an
	// active licence, and an unknown status fails closed (500, Paddle
	// retries) rather than defaulting to active.
	status, statusOK := mapPaddleStatus(sub.Status)
	if !statusOK {
		return fmt.Errorf("subscription %s has unknown status %q — refusing to provision", sub.ID, sub.Status)
	}

	tier, bundle, err := paddleProvisionPricePlan(sub)
	if err != nil {
		return err
	}

	// Resolve the customer email (custom_data → embedded customer → API).
	email := resolvePaddleEmail(sub)
	if email == "" {
		return fmt.Errorf("cannot resolve customer email for subscription %s (set custom_data.email or PADDLE_API_KEY)", sub.ID)
	}

	// ── Upsert tenant by email (shared with the Midtrans webhook) ──
	tenant, err := upsertTenantByEmail(app, email, strings.TrimSpace(sub.CustomData["phone"]), "paddle")
	if err != nil {
		return err
	}

	startsAt, expiresAt := subscriptionTimes(sub, tier)
	if status == "grace_period" && sub.CurrentBillingPeriod == nil {
		// No paid period in the snapshot: subscriptionTimes invented
		// an expiry from the billing cycle/tier default, which would
		// grant a full cycle of grace for a purchase that never paid.
		// Expire now; past_due keeps only the offline dunning window.
		expiresAt = time.Now().UTC().Format(time.RFC3339)
	}

	// Serialize the write phase on the tenant lock (see the lock
	// discipline note above): concurrent provisions for the same
	// tenant — e.g. subscription.created racing subscription.activated
	// under distinct event_ids — then mint one key/subscription
	// instead of two, and the subscription save cannot overwrite a
	// tenant-locked admin/pause write. The receipt email is sent
	// after the lock is released (SMTP must not block the tenant),
	// but still whenever a key was minted, even if the subscription
	// save below then fails — the same contract as before.
	receiptKey, err := func() (string, error) {
		unlockTenant := tenantLocks.lock(tenant.Id)
		defer unlockTenant()
		return paddleProvisionLocked(app, sub, tenant, tier, bundle, status, startsAt, expiresAt, sendReceipt)
	}()
	if receiptKey != "" {
		// Non-fatal: a failed receipt must not fail provisioning.
		if mailErr := sendReceiptEmail(email, receiptKey, tier, expiresAt); mailErr != nil {
			log.Printf("paddle webhook: receipt email to %q failed (non-fatal): %v", maskEmail(email), mailErr)
		}
	}
	return err
}

// paddleProvisionLocked is paddleProvision's write phase, run under
// the tenant lock. It returns the minted key when a receipt email is
// due (subscription.created for an active subscription), else "".
func paddleProvisionLocked(app core.App, sub *paddleSubscription, tenant *core.Record, tier, bundle, status, startsAt, expiresAt string, sendReceipt bool) (string, error) {
	receiptKey, bundle, err := paddleMintOrRefreshKey(app, sub, tier, bundle, status, expiresAt, sendReceipt)
	if err != nil {
		return "", err
	}
	if err := paddleUpsertSubscription(app, sub, tenant, tier, bundle, status, startsAt, expiresAt); err != nil {
		return receiptKey, err
	}
	return receiptKey, nil
}

// paddleMintOrRefreshKey is paddleProvisionLocked's key phase: mint a
// fresh license key for a new subscription, or refresh tier/expiry on
// the existing one. It returns the receipt key ("" unless a receipt
// email is due) and the bundle after the persisted-bundle fallback.
func paddleMintOrRefreshKey(app core.App, sub *paddleSubscription, tier, bundle, status, expiresAt string, sendReceipt bool) (string, string, error) {
	receiptKey := ""

	// ── Mint or refresh the license key ───────────────────────
	// Idempotent: a re-delivered subscription.created (after a restart
	// cleared the dedup map) must not mint a second key.
	keyRecord, err := app.FindFirstRecordByData("license_keys", "paddle_sub_id", sub.ID)
	if err != nil {
		keyColl, collErr := app.FindCollectionByNameOrId("license_keys")
		if collErr != nil {
			return "", bundle, fmt.Errorf("license_keys collection not found: %w", collErr)
		}
		key, genErr := generateLicenseKey(tier)
		if genErr != nil {
			return "", bundle, fmt.Errorf("failed to generate license key: %w", genErr)
		}
		keyRecord = core.NewRecord(keyColl)
		keyRecord.Set("key", key)
		keyRecord.Set("tier_key", tier)
		keyRecord.Set("status", "unused")
		keyRecord.Set("expires_at", expiresAt)
		maxStores, maxPOS, allowedTypes := tierQuotas(tier, bundle)
		keyRecord.Set("max_stores", maxStores)
		keyRecord.Set("max_pos_instances", maxPOS)
		if b, err := json.Marshal(allowedTypes); err == nil {
			keyRecord.Set("allowed_types", string(b))
		}
		keyRecord.Set("bundle_id", bundle)
		keyRecord.Set("paddle_sub_id", sub.ID)
		keyRecord.Set("payment_provider", "paddle")
		if saveErr := app.Save(keyRecord); saveErr != nil {
			return "", bundle, fmt.Errorf("failed to save license key for subscription %s: %w", sub.ID, saveErr)
		}
		log.Printf("paddle webhook: minted key %q (tier=%s, bundle=%s) for subscription %s", maskLicenseKey(key), tier, bundle, sub.ID)
		if sendReceipt && status == "active" {
			receiptKey = key
		}
	} else {
		// Refresh tier/expiry on the existing key (renewal / re-delivery),
		// under the per-key lock on the freshly re-fetched row so a
		// concurrent activation/add-on write is not overwritten.
		// Paddle renewals echo custom_data, but fall back to the persisted
		// bundle_id anyway: a bundle the customer is still paying for must
		// survive renewals. When the price map resolves a bundle for the
		// charged price it wins (plan change).
		freshKey, unlockKey, lockErr := lockWebhookLicenseKey(app, keyRecord)
		if lockErr != nil {
			return "", bundle, fmt.Errorf("failed to refresh license key for subscription %s: %w", sub.ID, lockErr)
		}
		if bundle == "" {
			bundle = freshKey.GetString("bundle_id")
		}
		freshKey.Set("tier_key", tier)
		freshKey.Set("expires_at", expiresAt)
		saveErr := app.Save(freshKey)
		unlockKey()
		if saveErr != nil {
			return "", bundle, fmt.Errorf("failed to refresh license key for subscription %s: %w", sub.ID, saveErr)
		}
	}
	return receiptKey, bundle, nil
}

// paddleUpsertSubscription is paddleProvisionLocked's subscription
// phase: sign the payload and upsert the subscriptions record.
func paddleUpsertSubscription(app core.App, sub *paddleSubscription, tenant *core.Record, tier, bundle, status, startsAt, expiresAt string) error {
	// ── Upsert the RSA-signed subscription ────────────────────
	// The signed payload carries the bundle-widened allowed types, so the
	// POS trusts the same payload shape regardless of how the bundle got
	// there (checkout webhook or trial activation).
	maxStores, maxPOS, allowedTypes := tierQuotas(tier, bundle)
	graceUntil := calculateGraceUntil(tier, mustParseTime(expiresAt)).Format(time.RFC3339)
	if status == "grace_period" && sub.Status != "past_due" {
		// Canceled/paused: access ends at the paid period end, not
		// period end plus the offline grace window.
		graceUntil = expiresAt
	}
	payload := SubscriptionPayload{
		TenantID:        tenant.Id,
		TierKey:         tier,
		Status:          status,
		MaxLocations:    maxStores,
		MaxPOSInstances: maxPOS,
		AllowedTypes:    allowedTypes,
		StartsAt:        startsAt,
		ExpiresAt:       expiresAt,
		GraceUntil:      graceUntil,
		IssuedAt:        time.Now().UTC().Format(time.RFC3339),
	}
	// D2: carry any admin-authored per-feature grants into the signed payload.
	payload.Features = featureGrantsForTenant(app, tenant.Id)
	payloadStr, signature, err := signSubscription(payload)
	if err != nil {
		return fmt.Errorf("failed to sign subscription: %w", err)
	}

	subRecord, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", sub.ID)
	if err != nil {
		subColl, collErr := app.FindCollectionByNameOrId("subscriptions")
		if collErr != nil {
			return fmt.Errorf("subscriptions collection not found: %w", collErr)
		}
		subRecord = core.NewRecord(subColl)
		subRecord.Set("paddle_sub_id", sub.ID)
	}
	subRecord.Set("payment_provider", "paddle")
	subRecord.Set("bundle_id", bundle)
	subRecord.Set("tenant_id", []string{tenant.Id})
	subRecord.Set("tier_key", tier)
	subRecord.Set("status", status)
	subRecord.Set("starts_at", startsAt)
	subRecord.Set("expires_at", expiresAt)
	subRecord.Set("grace_until", graceUntil)
	// Persist the tier's quota block on the subscription so /status and the
	// subscription.updated / canceled re-signs read current values instead of
	// zero values (mirrors renew.go's M5-audit fix).
	subRecord.Set("max_stores", maxStores)
	subRecord.Set("max_pos_instances", maxPOS)
	if b, err := json.Marshal(allowedTypes); err == nil {
		subRecord.Set("allowed_types", string(b))
	}
	subRecord.Set("signed_payload", payloadStr)
	subRecord.Set("signature", signature)
	if saveErr := app.Save(subRecord); saveErr != nil {
		return fmt.Errorf("failed to save subscription %s: %w", sub.ID, saveErr)
	}
	log.Printf("paddle webhook: provisioned subscription %s (tier=%s, tenant=%s)", sub.ID, tier, tenant.Id)
	return nil
}

// mustParseTime parses an RFC 3339 timestamp, falling back to now (the
// callers always pass values they just formatted, so this is defensive).
func mustParseTime(s string) time.Time {
	t, err := time.Parse(time.RFC3339, s)
	if err != nil {
		return time.Now().UTC()
	}
	return t
}

// upsertTenantByEmail finds or creates the tenants record for a webhook
// purchase, shared by the Paddle and Midtrans webhooks so both billing
// paths mint identical tenant records. The phone is backfilled when
// non-empty (Paddle checkout may collect it; Midtrans notifications do not
// carry one). New tenants get a placeholder api_key — the real key is
// minted at first activation (see activate.go), which is when the POS
// learns it — and have not completed OTP verification (register-first means
// buyers usually have, but the flag's meaning is "proved inbox ownership via
// verify-otp").
func upsertTenantByEmail(app core.App, email, phone, provider string) (*core.Record, error) {
	// Canonicalise at this shared boundary, not per caller: tenants are
	// stored lowercased (normalizeEmail), and a caller that hands over
	// a mixed-case or padded address (the Midtrans legacy path did)
	// missed the stored row and minted a second tenant for the same
	// buyer — or failed the email-field validation outright on padding.
	email = normalizeEmail(email)
	tenant, err := app.FindFirstRecordByData("tenants", "email", email)
	if err == nil {
		return reloadTenantBackfillingPhone(app, tenant, email, phone, provider)
	}

	tenantColl, collErr := app.FindCollectionByNameOrId("tenants")
	if collErr != nil {
		return nil, fmt.Errorf("tenants collection not found: %w", collErr)
	}
	tenant = core.NewRecord(tenantColl)
	tenant.Set("email", email)
	if phone != "" {
		tenant.Set("phone", phone)
	} else {
		tenant.Set("phone", "-")
	}
	// Placeholder api_key (never revealed): the customer's real api_key is
	// minted at first activation (see activate.go), which is when the POS
	// learns it. The bcrypt hash keeps the unique index satisfied.
	placeholder := generateAPIKey()
	hash, lookup, hashErr := hashAPIKey(placeholder)
	if hashErr != nil {
		return nil, fmt.Errorf("failed to hash placeholder api_key: %w", hashErr)
	}
	tenant.Set("api_key", hash)
	tenant.Set("api_key_lookup", lookup)
	tenant.Set("status", "active")
	// Purchase-created tenants have not completed OTP verification
	// (register-first means buyers usually have, but the flag's meaning is
	// "proved inbox ownership via verify-otp" — they can do that anytime
	// via request-otp).
	tenant.Set("email_verified", false)
	if saveErr := app.Save(tenant); saveErr != nil {
		// Unique-email race: a concurrent first purchase (or trial
		// claim / self-signup) for this email committed between the
		// lookup above and this insert, and the tenants(email)
		// unique index rejected ours. Adopt the winner — mirroring
		// createTenant — instead of failing a paid provisioning for
		// a tenant that now exists. A Save failure with no winner
		// row (validation, storage) stays an honest error.
		if winner, lookupErr := app.FindFirstRecordByData("tenants", "email", email); lookupErr == nil && winner != nil {
			log.Printf("%s webhook: tenant %q created concurrently (id=%s); adopting winner", provider, maskEmail(email), winner.Id)
			return reloadTenantBackfillingPhone(app, winner, email, phone, provider)
		}
		return nil, fmt.Errorf("failed to save tenant %q: %w", maskEmail(email), saveErr)
	}
	log.Printf("%s webhook: created tenant %q (id=%s)", provider, maskEmail(email), tenant.Id)
	return tenant, nil
}

// reloadTenantBackfillingPhone re-fetches an existing tenant under the
// per-tenant lock and backfills a placeholder phone from the checkout
// when one was supplied. Saving the whole record from an unlocked
// snapshot would overwrite a concurrent tenant-locked admin edit, so
// both the found-existing and create-race-winner paths funnel here.
func reloadTenantBackfillingPhone(app core.App, tenant *core.Record, email, phone, provider string) (*core.Record, error) {
	unlock := tenantLocks.lock(tenant.Id)
	defer unlock()
	fresh, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		return nil, fmt.Errorf("failed to reload tenant %q: %w", maskEmail(email), err)
	}
	if phone != "" && (fresh.GetString("phone") == "" || fresh.GetString("phone") == "-") {
		fresh.Set("phone", phone)
		if saveErr := app.Save(fresh); saveErr != nil {
			log.Printf("%s webhook: failed to backfill phone for tenant %q: %v", provider, maskEmail(email), saveErr)
		}
	}
	return fresh, nil
}

// paddleUpdate handles subscription.updated: refresh tier/status/expiry on
// the subscriptions record and keep the license key's tier/expiry in sync
// (so activation's expiry gate and machine limits match the Paddle truth).
func paddleUpdate(app core.App, ev paddleEvent) error {
	sub, err := parsePaddleSubscription(ev)
	if err != nil {
		return err
	}
	subRecord, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", sub.ID)
	if err != nil {
		// Unknown subscription (e.g. created before the webhook shipped) —
		// acknowledge and let provisioning happen on the next created event.
		log.Printf("paddle webhook: subscription.updated for unknown paddle_sub_id=%s (no local record)", sub.ID)
		return nil
	}
	// Serialize on the tenant lock and mutate the freshly re-fetched
	// row (see the lock discipline note above paddleProvision).
	subRecord, unlockTenant, err := lockWebhookSubscription(app, subRecord)
	if err != nil {
		return fmt.Errorf("failed to reload subscription %s: %w", sub.ID, err)
	}
	defer unlockTenant()

	// Unknown status fails closed BEFORE any mutation: keeping the
	// previous (active) status while extending expiry below would
	// grant entitlement on a status nobody has mapped.
	status, statusOK := mapPaddleStatus(sub.Status)
	if !statusOK {
		return fmt.Errorf("subscription %s has unknown status %q — refusing update", sub.ID, sub.Status)
	}
	if err := applyPaddlePriceUpdate(app, sub, subRecord); err != nil {
		return err
	}

	// Status follows Paddle: canceled/paused/past_due map to grace_period
	// (see mapPaddleStatus); only active/trialing reactivate.
	subRecord.Set("status", status)

	startsAt, expiresAt := paddleUpdateTimes(sub, subRecord)
	subRecord.Set("starts_at", startsAt)
	subRecord.Set("expires_at", expiresAt)
	// Persist the refreshed grace window too — the dashboard reads
	// grace_until from this record, so a stale value would make the account
	// page's "Grace until" disagree with the re-signed payload below.
	graceUntil := calculateGraceUntil(subRecord.GetString("tier_key"), mustParseTime(expiresAt)).Format(time.RFC3339)
	if status == "grace_period" && sub.Status != "past_due" {
		graceUntil = expiresAt
	}
	subRecord.Set("grace_until", graceUntil)
	syncPaddleKeyExpiry(app, sub.ID, expiresAt)

	// Re-sign with the current tier/status/expiry.
	payload := SubscriptionPayload{
		TenantID:        subRecord.GetString("tenant_id"),
		TierKey:         subRecord.GetString("tier_key"),
		Status:          subRecord.GetString("status"),
		MaxLocations:    subRecord.GetInt("max_stores"),
		MaxPOSInstances: subRecord.GetInt("max_pos_instances"),
		AllowedTypes:    parseAllowedTypes(subRecord.GetString("allowed_types")),
		StartsAt:        startsAt,
		ExpiresAt:       expiresAt,
		GraceUntil:      graceUntil,
		IssuedAt:        time.Now().UTC().Format(time.RFC3339),
	}
	// D2: carry any admin-authored per-feature grants into the signed payload.
	payload.Features = featureGrantsForTenant(app, subRecord.GetString("tenant_id"))
	payloadStr, signature, err := signSubscription(payload)
	if err != nil {
		return fmt.Errorf("failed to sign updated subscription: %w", err)
	}
	subRecord.Set("signed_payload", payloadStr)
	subRecord.Set("signature", signature)
	if err := app.Save(subRecord); err != nil {
		return fmt.Errorf("failed to save updated subscription %s: %w", sub.ID, err)
	}
	log.Printf("paddle webhook: updated subscription %s (status=%s, expires=%s)", sub.ID, payload.Status, expiresAt)
	return nil
}

// applyPaddlePriceUpdate applies a plan-change price (tier, bundle,
// quotas) to the subscription and its license key. An unmapped price
// or a billing interval disagreeing with the price-mapped period
// refuses before any mutation.
func applyPaddlePriceUpdate(app core.App, sub *paddleSubscription, subRecord *core.Record) error {
	priceID := ""
	if len(sub.Items) > 0 {
		priceID = sub.Items[0].Price.ID
	}
	if priceID != "" {
		tier, period, bundle, ok := paddleTierForPrice(priceID)
		if !ok {
			// An unmapped price (plan change to a price the operator
			// never mapped) must 500 like provisioning does, not ack
			// while extending expiry at the old tier.
			return fmt.Errorf("price %q is not mapped in PADDLE_PRICE_TIERS", priceID)
		}
		if sub.BillingCycle != nil && sub.BillingCycle.Interval != "" {
			if interval := strings.ToLower(strings.TrimSpace(sub.BillingCycle.Interval)); interval != period {
				return fmt.Errorf("billing_cycle.interval %q disagrees with price-mapped period %q for price %q — rejecting", interval, period, priceID)
			}
		}
		subRecord.Set("tier_key", tier)
		// A plan-change price may carry no bundle segment; keep the
		// persisted bundle so an update event never strips kds from a
		// key that's still paying for it.
		if bundle == "" {
			bundle = subRecord.GetString("bundle_id")
		}
		subRecord.Set("bundle_id", bundle)
		// Refresh the tier's quota block so the re-sign below reads the new
		// tier's limits, not the ones captured at provisioning time.
		maxStores, maxPOS, allowedTypes := tierQuotas(tier, bundle)
		subRecord.Set("max_stores", maxStores)
		subRecord.Set("max_pos_instances", maxPOS)
		if b, err := json.Marshal(allowedTypes); err == nil {
			subRecord.Set("allowed_types", string(b))
		}
		if keyRecord, err := app.FindFirstRecordByData("license_keys", "paddle_sub_id", sub.ID); err == nil {
			if freshKey, unlockKey, lockErr := lockWebhookLicenseKey(app, keyRecord); lockErr == nil {
				freshKey.Set("tier_key", tier)
				freshKey.Set("bundle_id", bundle)
				freshKey.Set("max_stores", maxStores)
				freshKey.Set("max_pos_instances", maxPOS)
				if b, err := json.Marshal(allowedTypes); err == nil {
					freshKey.Set("allowed_types", string(b))
				}
				saveErr := app.Save(freshKey)
				unlockKey()
				if saveErr != nil {
					log.Printf("paddle webhook: failed to sync key tier for %s: %v", sub.ID, saveErr)
				}
			} else {
				log.Printf("paddle webhook: failed to sync key tier for %s: %v", sub.ID, lockErr)
			}
		}
	}
	return nil
}

// paddleUpdateTimes resolves the period to persist: the snapshot's
// billing period, or the persisted one when the snapshot has none.
func paddleUpdateTimes(sub *paddleSubscription, subRecord *core.Record) (startsAt, expiresAt string) {
	startsAt, expiresAt = subscriptionTimes(sub, subRecord.GetString("tier_key"))
	if sub.CurrentBillingPeriod == nil {
		// No period in the snapshot: subscriptionTimes invented an
		// expiry from now, so every period-less update would extend
		// entitlement by a cycle. Keep the persisted period instead.
		if existing := subRecord.GetDateTime("expires_at").Time(); !existing.IsZero() {
			expiresAt = existing.Format(time.RFC3339)
		}
		if existing := subRecord.GetDateTime("starts_at").Time(); !existing.IsZero() {
			startsAt = existing.Format(time.RFC3339)
		}
	}
	return startsAt, expiresAt
}

// syncPaddleKeyExpiry mirrors the subscription expiry onto the
// license key, logging (not failing) a sync error. The key row is
// reloaded under lockWebhookLicenseKey before the write so a
// concurrent activation or renewal update is not clobbered by a
// stale record.
func syncPaddleKeyExpiry(app core.App, subID, expiresAt string) {
	if keyRecord, err := app.FindFirstRecordByData("license_keys", "paddle_sub_id", subID); err == nil {
		if freshKey, unlockKey, lockErr := lockWebhookLicenseKey(app, keyRecord); lockErr == nil {
			freshKey.Set("expires_at", expiresAt)
			saveErr := app.Save(freshKey)
			unlockKey()
			if saveErr != nil {
				log.Printf("paddle webhook: failed to sync key expiry for %s: %v", subID, saveErr)
			}
		} else {
			log.Printf("paddle webhook: failed to sync key expiry for %s: %v", subID, lockErr)
		}
	}
}

// paddleSetGrace handles subscription.canceled / paused / past_due: the
// customer keeps access through the paid period, so the subscription moves
// to grace_period. For canceled/paused grace_until is the scheduled
// cancellation (or billing period end); for past_due the renewal charge
// failed, so grace_until is the paid period end plus the tier's offline
// grace window — the dunning window in which a successful retry
// (subscription.updated/resumed, status active) restores entitlement.
func paddleSetGrace(app core.App, ev paddleEvent) error {
	sub, err := parsePaddleSubscription(ev)
	if err != nil {
		return err
	}
	subRecord, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", sub.ID)
	if err != nil {
		log.Printf("paddle webhook: %s for unknown paddle_sub_id=%s (no local record)", ev.EventType, sub.ID)
		return nil
	}
	subRecord, unlockTenant, err := lockWebhookSubscription(app, subRecord)
	if err != nil {
		return fmt.Errorf("failed to reload subscription %s: %w", sub.ID, err)
	}
	defer unlockTenant()

	graceUntil := subRecord.GetDateTime("expires_at").Time().Format(time.RFC3339)
	if ev.EventType == "subscription.past_due" {
		// GetDateTime, not mustParseTime(GetString): PocketBase stores
		// dates as "2006-01-02 15:04:05.000Z", which RFC 3339 parsing
		// rejects (mustParseTime would silently fall back to now).
		graceUntil = calculateGraceUntil(subRecord.GetString("tier_key"), subRecord.GetDateTime("expires_at").Time()).Format(time.RFC3339)
	} else {
		// The snapshot's grace candidate (scheduled cancellation, else
		// billing period end) was honoured verbatim: an absurd
		// timestamp minted a signed grace_period payload running
		// millennia past the paid period, and an unparseable one was
		// signed as-is. Same ten-year house bound as subscriptionTimes:
		// a candidate beyond it, or unparseable, is treated like an
		// absent one — grace stays at the paid period end on the
		// record. A candidate inside the bound (including a past
		// effective date: an immediate cancellation) still stands,
		// normalized to UTC.
		candidate, source := "", ""
		if sub.ScheduledChange != nil && sub.ScheduledChange.EffectiveAt != "" {
			candidate, source = sub.ScheduledChange.EffectiveAt, "scheduled_change effective_at"
		} else if sub.CurrentBillingPeriod != nil && sub.CurrentBillingPeriod.EndsAt != "" {
			candidate, source = sub.CurrentBillingPeriod.EndsAt, "current_billing_period ends_at"
		}
		if candidate != "" {
			if t, err := time.Parse(time.RFC3339, candidate); err != nil {
				log.Printf("paddle subscription %s: %s %q is unparseable; using paid period end as grace_until", sub.ID, source, candidate)
			} else if t.After(time.Now().UTC().AddDate(10, 0, 0)) {
				log.Printf("paddle subscription %s: %s %s exceeds the 10-year term bound; using paid period end as grace_until", sub.ID, source, candidate)
			} else {
				graceUntil = t.UTC().Format(time.RFC3339)
			}
		}
	}
	return paddleDowngradeSubscriptionLocked(app, subRecord, graceUntil, ev.EventType)
}

// paddleDowngradeForTransaction downgrades entitlement for a
// transaction.revoked / transaction.refunded event: the subscription named
// on the transaction moves to grace_period until its paid period end,
// mirroring the Midtrans refund path (midtransSetGrace). A transaction
// with no subscription_id, or one we have no local record of, acknowledges
// without action — there is no entitlement to downgrade.
func paddleDowngradeForTransaction(app core.App, ev paddleEvent) error {
	txn, err := parsePaddleTransaction(ev)
	if err != nil {
		return err
	}
	if txn.SubscriptionID == "" {
		log.Printf("paddle webhook: %s event=%s carries no subscription_id — no entitlement to downgrade", ev.EventType, ev.EventID)
		return nil
	}
	subRecord, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", txn.SubscriptionID)
	if err != nil {
		log.Printf("paddle webhook: %s for unknown paddle_sub_id=%s (no local record)", ev.EventType, txn.SubscriptionID)
		return nil
	}
	return paddleDowngradeSubscription(app, subRecord, subRecord.GetDateTime("expires_at").Time().Format(time.RFC3339), ev.EventType)
}

// paddleDowngradeForSubscriptionRefund is the subscription.payment_refunded
// twin of paddleDowngradeForTransaction (subscription-entity payload).
func paddleDowngradeForSubscriptionRefund(app core.App, ev paddleEvent) error {
	sub, err := parsePaddleSubscription(ev)
	if err != nil {
		return err
	}
	subRecord, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", sub.ID)
	if err != nil {
		log.Printf("paddle webhook: %s for unknown paddle_sub_id=%s (no local record)", ev.EventType, sub.ID)
		return nil
	}
	return paddleDowngradeSubscription(app, subRecord, subRecord.GetDateTime("expires_at").Time().Format(time.RFC3339), ev.EventType)
}

// paddleDowngradeSubscription serializes on the tenant lock and
// re-fetches the subscription row under it, then downgrades. Callers
// that already hold the tenant lock (paddleSetGrace, paddleResume)
// call paddleDowngradeSubscriptionLocked directly — the lock is not
// re-entrant.
func paddleDowngradeSubscription(app core.App, subRecord *core.Record, graceUntil, eventType string) error {
	fresh, unlockTenant, err := lockWebhookSubscription(app, subRecord)
	if err != nil {
		return fmt.Errorf("failed to reload subscription %s: %w", subRecord.GetString("paddle_sub_id"), err)
	}
	defer unlockTenant()
	// The caller's grace_until was derived from the pre-lock snapshot
	// (the paid period end). Cap it at the fresh row's expires_at so
	// a concurrently shortened period is not resurrected; an earlier
	// caller-chosen grace_until stands.
	if freshExpiry := fresh.GetDateTime("expires_at").Time(); !freshExpiry.IsZero() {
		if grace, perr := time.Parse(time.RFC3339, graceUntil); perr == nil && grace.After(freshExpiry) {
			graceUntil = freshExpiry.Format(time.RFC3339)
		}
	}
	return paddleDowngradeSubscriptionLocked(app, fresh, graceUntil, eventType)
}

// paddleDowngradeSubscriptionLocked moves a subscription record to
// grace_period with the given grace_until and re-signs the payload.
// The caller must hold the tenant lock and pass the freshly
// re-fetched record. Idempotent and monotonic: redelivery (fresh
// event_id, or after a restart forgets the dedup map) converges on
// the same state and never extends an existing grace_until; terminal
// records (expired/revoked/paused-by-admin) are left untouched so a
// late downgrade event cannot resurrect entitlement.
func paddleDowngradeSubscriptionLocked(app core.App, subRecord *core.Record, graceUntil, eventType string) error {
	switch subRecord.GetString("status") {
	case "active", "grace_period":
	default:
		log.Printf("paddle webhook: %s for subscription %s in status %q — leaving untouched",
			eventType, subRecord.GetString("paddle_sub_id"), subRecord.GetString("status"))
		return nil
	}
	if subRecord.GetString("status") == "grace_period" {
		if existing := subRecord.GetDateTime("grace_until").Time(); !existing.IsZero() {
			if next, err := time.Parse(time.RFC3339, graceUntil); err == nil && existing.Before(next) {
				graceUntil = existing.Format(time.RFC3339)
			}
		}
	}
	subRecord.Set("status", "grace_period")
	subRecord.Set("grace_until", graceUntil)

	payload := SubscriptionPayload{
		TenantID:        subRecord.GetString("tenant_id"),
		TierKey:         subRecord.GetString("tier_key"),
		Status:          "grace_period",
		MaxLocations:    subRecord.GetInt("max_stores"),
		MaxPOSInstances: subRecord.GetInt("max_pos_instances"),
		AllowedTypes:    parseAllowedTypes(subRecord.GetString("allowed_types")),
		StartsAt:        subRecord.GetString("starts_at"),
		ExpiresAt:       subRecord.GetString("expires_at"),
		GraceUntil:      graceUntil,
		IssuedAt:        time.Now().UTC().Format(time.RFC3339),
	}
	// D2: carry any admin-authored per-feature grants into the signed payload.
	payload.Features = featureGrantsForTenant(app, subRecord.GetString("tenant_id"))
	payloadStr, signature, err := signSubscription(payload)
	if err != nil {
		return fmt.Errorf("failed to sign %s subscription: %w", eventType, err)
	}
	subRecord.Set("signed_payload", payloadStr)
	subRecord.Set("signature", signature)
	if err := app.Save(subRecord); err != nil {
		return fmt.Errorf("failed to save %s subscription %s: %w", eventType, subRecord.GetString("paddle_sub_id"), err)
	}
	log.Printf("paddle webhook: %s -> grace_period for subscription %s (grace_until=%s)", eventType, subRecord.GetString("paddle_sub_id"), graceUntil)
	return nil
}

// paddleResume handles subscription.resumed: back to active with the
// current billing period.
func paddleResume(app core.App, ev paddleEvent) error {
	sub, err := parsePaddleSubscription(ev)
	if err != nil {
		return err
	}
	subRecord, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", sub.ID)
	if err != nil {
		log.Printf("paddle webhook: subscription.resumed for unknown paddle_sub_id=%s", sub.ID)
		return nil
	}
	subRecord, unlockTenant, err := lockWebhookSubscription(app, subRecord)
	if err != nil {
		return fmt.Errorf("failed to reload subscription %s: %w", sub.ID, err)
	}
	defer unlockTenant()
	// The event name alone does not reactivate: a resumed snapshot
	// still reporting canceled/paused/past_due (out-of-order delivery)
	// downgrades to grace without extending expiry, and an unknown
	// status fails closed.
	status, statusOK := mapPaddleStatus(sub.Status)
	if !statusOK {
		return fmt.Errorf("subscription %s has unknown status %q — refusing resume", sub.ID, sub.Status)
	}
	if status != "active" {
		return paddleDowngradeSubscriptionLocked(app, subRecord,
			subRecord.GetDateTime("expires_at").Time().Format(time.RFC3339), ev.EventType)
	}
	subRecord.Set("status", "active")
	startsAt, expiresAt := subscriptionTimes(sub, subRecord.GetString("tier_key"))
	if sub.CurrentBillingPeriod == nil {
		// No period in the snapshot: subscriptionTimes invented an
		// expiry from now (billing cycle / tier default), so a
		// period-less resume would resurrect a lapsed subscription
		// for a full unpaid cycle. Keep the persisted period
		// instead, mirroring paddleUpdate; only a snapshot carrying
		// an actual billing period moves the window.
		if existing := subRecord.GetDateTime("expires_at").Time(); !existing.IsZero() {
			expiresAt = existing.Format(time.RFC3339)
		}
		if existing := subRecord.GetDateTime("starts_at").Time(); !existing.IsZero() {
			startsAt = existing.Format(time.RFC3339)
		}
	}
	subRecord.Set("starts_at", startsAt)
	subRecord.Set("expires_at", expiresAt)
	// Resume restores the billing period — persist the refreshed grace
	// window on the record AND re-sync the license key's expiry, or /me and
	// the POS would keep the canceled-era dates while the signed payload
	// says otherwise.
	graceUntil := calculateGraceUntil(subRecord.GetString("tier_key"), mustParseTime(expiresAt)).Format(time.RFC3339)
	subRecord.Set("grace_until", graceUntil)
	if keyRecord, err := app.FindFirstRecordByData("license_keys", "paddle_sub_id", sub.ID); err == nil {
		if freshKey, unlockKey, lockErr := lockWebhookLicenseKey(app, keyRecord); lockErr == nil {
			freshKey.Set("expires_at", expiresAt)
			saveErr := app.Save(freshKey)
			unlockKey()
			if saveErr != nil {
				log.Printf("paddle webhook: failed to sync key expiry on resume for %s: %v", sub.ID, saveErr)
			}
		} else {
			log.Printf("paddle webhook: failed to sync key expiry on resume for %s: %v", sub.ID, lockErr)
		}
	}
	payload := SubscriptionPayload{
		TenantID:        subRecord.GetString("tenant_id"),
		TierKey:         subRecord.GetString("tier_key"),
		Status:          "active",
		MaxLocations:    subRecord.GetInt("max_stores"),
		MaxPOSInstances: subRecord.GetInt("max_pos_instances"),
		AllowedTypes:    parseAllowedTypes(subRecord.GetString("allowed_types")),
		StartsAt:        startsAt,
		ExpiresAt:       expiresAt,
		GraceUntil:      graceUntil,
		IssuedAt:        time.Now().UTC().Format(time.RFC3339),
	}
	// D2: carry any admin-authored per-feature grants into the signed payload.
	payload.Features = featureGrantsForTenant(app, subRecord.GetString("tenant_id"))
	payloadStr, signature, err := signSubscription(payload)
	if err != nil {
		return fmt.Errorf("failed to sign resumed subscription: %w", err)
	}
	subRecord.Set("signed_payload", payloadStr)
	subRecord.Set("signature", signature)
	if err := app.Save(subRecord); err != nil {
		return fmt.Errorf("failed to save resumed subscription %s: %w", sub.ID, err)
	}
	log.Printf("paddle webhook: resumed subscription %s -> active", sub.ID)
	return nil
}

// parseAllowedTypes decodes the JSON array stored on subscriptions
// (defensive: a legacy record may hold an empty string).
func parseAllowedTypes(raw string) []string {
	if strings.TrimSpace(raw) == "" {
		return []string{}
	}
	var out []string
	if err := json.Unmarshal([]byte(raw), &out); err != nil {
		return []string{}
	}
	return out
}
