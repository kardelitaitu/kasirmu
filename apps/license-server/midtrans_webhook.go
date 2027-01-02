package main

// Midtrans payment-notification webhook (Phase 2 of subscription-tiers.md
// §2, ADR #39).
//
// Midtrans POSTs payment notifications to /api/v1/midtrans/webhook for
// every transaction — including each recurring charge of a Subscription API
// subscription. The endpoint verifies the signature_key (SHA512 over
// order_id + status_code + gross_amount + serverkey — Midtrans's documented
// scheme, see docs.midtrans.com/reference/handle-notifications), dedups by
// transaction_id, then provisions/updates the same PocketBase records the
// Paddle webhook does, so the POS sees byte-identical RSA-signed payloads
// regardless of billing provider.
//
// Tier resolution (G4#2): the Snap checkout persisted a checkout-intent
// record (tier/period/bundle/amount/tenant keyed by order_id) before the
// charge existed, and the handler provisions from THAT — gross_amount is
// verified exact against the intent, and the custom fields the checkout
// embedded are cross-checked against it. The amount map
// (MIDTRANS_PRICE_TIERS) no longer decides what a settled charge mints;
// it only prices new checkouts and resolves recurring charges on known
// subscriptions, which never carry an intent. A settled charge with no
// intent and no known subscription mints nothing (fail safe — see
// midtrans_checkout_intent.go for the full policy).
//
// Failed charges (cancel/expire/deny) move the subscription to
// grace_period with grace_until at the current expires_at — the customer
// keeps access through the paid period, mirroring paddleSetGrace.
//
// Env vars:
//
//	MIDTRANS_SERVER_KEY   (required) — server key for signature verification
//	MIDTRANS_API_URL      (optional) — Core API base for refund/chargeback
//	                      status confirmation; defaults to
//	                      https://api.midtrans.com (sandbox derived from
//	                      MIDTRANS_SNAP_URL when that points at sandbox)
//	MIDTRANS_PRICE_TIERS  (required for provisioning) — comma-separated
//	                      "gross_amount:tier_key[:period]" pairs, e.g.
//	                      "149000:plus:month,1490000:plus:year"
//
// The webhook is server-to-server: it does NOT enforce the web CORS
// allowlist (Midtrans sends no Origin) — the signature is the gate.

import (
	"crypto/sha512"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"net/url"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// midtransWebhookPath is the route registered in main.go.
const midtransWebhookPath = "/api/v1/midtrans/webhook"

// midtransDedupTTL keeps a processed transaction_id in memory long enough to
// cover Midtrans's retry window. A restart forgets it; provisioning is
// idempotent anyway (midtrans_sub_id/midtrans_order_id upserts), so a
// re-delivered notification after a restart converges instead of
// duplicating.
const midtransDedupTTL = 24 * time.Hour

// midtransDedupStore remembers processed transaction_ids so Midtrans
// retries are no-ops. Mirrors paddleDedup.
type midtransDedupStore struct {
	mu       sync.Mutex
	events   map[string]time.Time
	inflight map[string]bool
}

var midtransDedup = &midtransDedupStore{events: make(map[string]time.Time), inflight: make(map[string]bool)}

// claim atomically reserves a settlement transaction_id for
// processing: exactly one of any number of concurrent duplicate
// deliveries wins, the rest are answered "duplicate" instead of
// racing provisioning (two winners could both find no license key
// and mint two). The winner must call remember on success or release
// on failure — release is what lets Midtrans's retry of a 500
// re-enter. Only the settlement arm claims: refund/cancel arms reuse
// the transaction_id with a different status and must not be blocked.
func (s *midtransDedupStore) claim(id string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := time.Now()
	for oldID, exp := range s.events {
		if !now.Before(exp) {
			delete(s.events, oldID)
		}
	}
	if _, done := s.events[id]; done || s.inflight[id] {
		return false
	}
	if s.inflight == nil {
		s.inflight = make(map[string]bool)
	}
	s.inflight[id] = true
	return true
}

// release drops an in-flight claim without recording the transaction
// as processed (provisioning answered 500; the retry must re-enter).
func (s *midtransDedupStore) release(id string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.inflight, id)
}

// remember records id as processed for the dedup TTL. Call it only after the
// notification's work has succeeded — never before, or the provider's retry of
// a failed delivery is rejected as a duplicate.
func (s *midtransDedupStore) remember(id string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.inflight, id)
	s.events[id] = time.Now().Add(midtransDedupTTL)
}

// resetMidtransDedup clears the dedup map (test hook, mirroring
// resetPaddleDedup).
func resetMidtransDedup() {
	midtransDedup.mu.Lock()
	defer midtransDedup.mu.Unlock()
	midtransDedup.events = make(map[string]time.Time)
	midtransDedup.inflight = make(map[string]bool)
}

// ── Payload type ─────────────────────────────────────────────────────

// midtransNotification is the subset of a Midtrans payment notification the
// provisioning logic needs. Unknown fields are ignored (encoding/json) —
// Midtrans recommends a non-strict parse because it adds fields over time.
// custom_field1/2/3/4 are echoed back from the checkout's custom fields:
//
//	custom_field1 = tier_key
//	custom_field2 = buyer email (register-first, same as Paddle's
//	               custom_data.email)
//	custom_field3 = billing period (month/year — cross-checked against
//	               the price-map period, so a tampered cadence can't
//	               drift the expiry; monthly/yearly also accepted)
//	custom_field4 = bundle_id (C3.2 vertical bundles — cross-checked
//	               against the price map, never trusted alone)
type midtransNotification struct {
	TransactionID     string `json:"transaction_id"`
	OrderID           string `json:"order_id"`
	SubscriptionID    string `json:"subscription_id"`
	TransactionStatus string `json:"transaction_status"`
	StatusCode        string `json:"status_code"`
	FraudStatus       string `json:"fraud_status"`
	GrossAmount       string `json:"gross_amount"`
	RefundAmount      string `json:"refund_amount"`
	PaymentType       string `json:"payment_type"`
	SignatureKey      string `json:"signature_key"`
	SettlementTime    string `json:"settlement_time"`
	CustomField1      string `json:"custom_field1"`
	CustomField2      string `json:"custom_field2"`
	CustomField3      string `json:"custom_field3"`
	CustomField4      string `json:"custom_field4"`
}

// ── Signature verification ───────────────────────────────────────────

// midtransServerKey returns the configured server key, or "" when
// MIDTRANS_SERVER_KEY is unset (the endpoint then answers 503).
func midtransServerKey() string {
	return strings.TrimSpace(os.Getenv("MIDTRANS_SERVER_KEY"))
}

// verifyMidtransSignature recomputes the notification's signature_key as
// SHA512(order_id + status_code + gross_amount + serverkey) — Midtrans's
// documented scheme — and compares constant-time. Returns false when the
// secret or signature is missing.
func verifyMidtransSignature(n midtransNotification, secret string) bool {
	if n.SignatureKey == "" || secret == "" {
		return false
	}
	canonical := n.OrderID + n.StatusCode + n.GrossAmount + secret
	sum := sha512.Sum512([]byte(canonical))
	expected := hex.EncodeToString(sum[:])
	return len(n.SignatureKey) == len(expected) &&
		subtle.ConstantTimeCompare([]byte(n.SignatureKey), []byte(expected)) == 1
}

// ── Tier & amount resolution ─────────────────────────────────────────

// midtransPriceTiers parses MIDTRANS_PRICE_TIERS: comma-separated
// "gross_amount:tier_key[:period][:bundle_id]" pairs. The period (default
// "year") is the plan's billing cycle — the recurring charge cadence that
// expiry extends by. The optional bundle_id (C3.2) marks a vertical-bundle
// price: the fixed amount pays for the tier PLUS the bundle, so the webhook
// mints with tierQuotas(tier, bundle) and the checkout charges the same
// amount (e.g. "1740000:plus:year:restaurant_starter").
//
// An unknown bundle id is rejected at parse time rather than no-op'd: a
// typo'd bundle in the map must fail provisioning loudly (webhook 500 +
// Midtrans retry), never silently mint a plain license for a bundle-priced
// amount.
func midtransPriceTiers() (map[string]string, error) {
	v := strings.TrimSpace(os.Getenv("MIDTRANS_PRICE_TIERS"))
	if v == "" {
		return nil, fmt.Errorf("MIDTRANS_PRICE_TIERS is required — without it every Midtrans webhook fails provisioning with 500; set it to comma-separated gross_amount:tier_key[:period][:bundle_id] pairs, e.g. 149000:plus:month,1740000:plus:year:restaurant_starter")
	}
	m := make(map[string]string)
	for _, pair := range strings.Split(v, ",") {
		parts := strings.Split(strings.TrimSpace(pair), ":")
		if len(parts) < 2 || len(parts) > 4 {
			return nil, fmt.Errorf("MIDTRANS_PRICE_TIERS has a malformed entry %q — expected gross_amount:tier_key[:period][:bundle_id] pairs, e.g. 149000:plus:month or 1740000:plus:year:restaurant_starter", strings.TrimSpace(pair))
		}
		amount := normalizeMidtransAmount(parts[0])
		tier := strings.TrimSpace(parts[1])
		// The amount must canonicalize to a whole-rupiah integer: a
		// fractional or junk amount ("149000.99", "149000.junk") keeps
		// its non-digit characters through normalizeMidtransAmount, and
		// keying a tier by it would either never match a real charge or
		// — before exact normalization — silently match the truncated
		// prefix. Fail loudly so the operator fixes the map.
		if amount == "" || tier == "" || strings.IndexFunc(amount, func(r rune) bool { return r < '0' || r > '9' }) >= 0 {
			return nil, fmt.Errorf("MIDTRANS_PRICE_TIERS has a malformed entry %q — expected gross_amount:tier_key[:period][:bundle_id] pairs", strings.TrimSpace(pair))
		}
		period := "year"
		if len(parts) >= 3 && strings.TrimSpace(parts[2]) != "" {
			period = strings.TrimSpace(parts[2])
		}
		bundle := ""
		if len(parts) == 4 {
			bundle = normalizeBundleID(parts[3])
			if bundle == "" {
				return nil, fmt.Errorf("MIDTRANS_PRICE_TIERS entry %q has an unknown bundle_id %q — recognized bundles: restaurant_starter", strings.TrimSpace(pair), strings.TrimSpace(parts[3]))
			}
		}
		if !knownTierKey(tier) || !knownBillingPeriod(period) {
			return nil, fmt.Errorf("MIDTRANS_PRICE_TIERS entry %q has unknown tier %q or period %q — tiers: free/plus/pro/premium/enterprise, periods: month/year", strings.TrimSpace(pair), tier, period)
		}
		if _, dup := m[amount]; dup {
			return nil, fmt.Errorf("MIDTRANS_PRICE_TIERS has duplicate gross_amount %q — one amount maps to exactly one tier", amount)
		}
		m[amount] = tier + ":" + period + ":" + bundle
	}
	return m, nil
}

// normalizeMidtransAmount canonicalizes Midtrans's gross_amount formatting
// ("149000.00", "149000", "5539") to the integer form the price map is
// keyed by — EXACTLY. Only an all-zero fraction is dropped: a non-zero
// fraction is preserved in canonical form ("149000.990" → "149000.99"),
// and a malformed amount ("149000.junk", "+149000", "-149000.00") is
// returned trimmed but otherwise untouched. Truncating at "." instead
// made "149000.99" match the 149000 tier and checkout intent, and made
// clawback amounts "50000.99" vs "50000.00" compare equal; preserving
// the fraction/junk means such amounts match no integer price, intent,
// or different amount, while identical amounts still compare equal.
// Zero canonicalizes to "" (the pre-existing sentinel), so a zero price
// can never key a tier.
func normalizeMidtransAmount(amount string) string {
	a := strings.TrimSpace(amount)
	intPart, fracPart, hasFrac := strings.Cut(a, ".")
	if intPart == "" || strings.IndexFunc(intPart, func(r rune) bool { return r < '0' || r > '9' }) >= 0 {
		return a
	}
	if hasFrac && (fracPart == "" || strings.IndexFunc(fracPart, func(r rune) bool { return r < '0' || r > '9' }) >= 0) {
		return a
	}
	intPart = strings.TrimLeft(intPart, "0")
	if intPart == "" {
		intPart = "0"
	}
	fracPart = strings.TrimRight(fracPart, "0")
	if fracPart == "" {
		if intPart == "0" {
			return ""
		}
		return intPart
	}
	return intPart + "." + fracPart
}

// midtransPriceForAmount resolves the price-map entry (tier:period) for a
// gross_amount, or ("", false) when the amount is not mapped — the handler
// then answers 500 so Midtrans retries until the operator fixes the map.
func midtransPriceForAmount(amount string) (string, bool) {
	m, err := midtransPriceTiers()
	if err != nil {
		return "", false
	}
	entry, ok := m[normalizeMidtransAmount(amount)]
	return entry, ok
}

// midtransTierForNotification resolves the tier, period, and bundle for a
// notification from the amount map. Since G4#2 this is the LEGACY path,
// used only for recurring charges on a known subscription (no checkout
// intent can exist for them — see midtrans_checkout_intent.go) and never
// to mint a new licence. The fixed IDR amount is authoritative there:
// custom_field1 (tier), custom_field3 (period), and custom_field4
// (bundle, C3.2) are cross-checked against the price-map entry, so a
// tampered custom field can never raise the tier, add a bundle the buyer
// didn't pay for, or drift the renewal cadence.
func midtransTierForNotification(n midtransNotification) (tier, period, bundle string, err error) {
	priceEntry, ok := midtransPriceForAmount(n.GrossAmount)
	if !ok {
		return "", "", "", fmt.Errorf("gross_amount %q is not mapped in MIDTRANS_PRICE_TIERS", n.GrossAmount)
	}
	tier, rest, _ := strings.Cut(priceEntry, ":")
	period, bundle, _ = strings.Cut(rest, ":")
	if cf := strings.TrimSpace(n.CustomField1); cf != "" && cf != tier {
		return "", "", "", fmt.Errorf("custom_field1 tier %q disagrees with price-mapped tier %q for amount %q — rejecting", cf, tier, n.GrossAmount)
	}
	// The period must match the price the buyer actually paid — a renewal
	// charging the yearly amount but claiming a monthly cadence (or vice
	// versa) would otherwise let midtransChargeExpiry extend the wrong
	// interval. The website's monthly/yearly vocabulary is normalized so a
	// legacy charge that embedded it still passes.
	if cf := strings.TrimSpace(n.CustomField3); cf != "" && normalizeMidtransPeriod(cf) != period {
		return "", "", "", fmt.Errorf("custom_field3 period %q disagrees with price-mapped period %q for amount %q — rejecting", cf, period, n.GrossAmount)
	}
	// A bundle claim must match the price the buyer actually paid — paying
	// the plain amount and claiming a bundle in custom_field4 is rejected
	// (the 500 makes Midtrans retry and the operator sees the mismatch).
	if cf := strings.TrimSpace(n.CustomField4); cf != "" && cf != bundle {
		return "", "", "", fmt.Errorf("custom_field4 bundle %q disagrees with price-mapped bundle %q for amount %q — rejecting", cf, bundle, n.GrossAmount)
	}
	return tier, period, bundle, nil
}

// normalizeMidtransPeriod is an alias for the shared normalizeBillingPeriod
// helper, used by the webhook's custom_field3 cross-check. Both the checkout
// (midtransAmountForTier) and the webhook use the same vocabulary normalization
// so they agree on what "monthly" means.
var normalizeMidtransPeriod = normalizeBillingPeriod

// ── Charge status mapping ────────────────────────────────────────────

// midtransChargeSucceeded reports whether the notification is a settled
// charge: status_code 200 + transaction_status settlement/capture + fraud
// accept when present (Midtrans's documented success triple).
func midtransChargeSucceeded(n midtransNotification) bool {
	if n.StatusCode != "200" {
		return false
	}
	switch n.TransactionStatus {
	case "settlement", "capture":
	default:
		return false
	}
	return n.FraudStatus == "" || strings.EqualFold(n.FraudStatus, "accept")
}

// midtransChargeFailed reports whether the notification is a definitive
// failure that should move the subscription to grace.
//
// transaction_status is NOT covered by the signature (which binds
// order_id + status_code + gross_amount), so a captured settlement
// notification could be mutated to cancel/expire/deny. Genuine
// cancel/expire/deny notifications carry non-200 status codes, and the
// signed status_code cannot be forged, so those arms require it.
// Refund/partial_refund/chargeback genuinely arrive with status_code
// 200, so the signed fields cannot distinguish them from a mutated
// settlement: those arms additionally require server-side confirmation
// against the Midtrans status API before any mutation (see
// confirmMidtransClawback) — this predicate only routes them there.
func midtransChargeFailed(n midtransNotification) bool {
	switch n.TransactionStatus {
	case "cancel", "expire", "deny":
		return n.StatusCode != "200"
	case "refund", "partial_refund", "chargeback", "partial_chargeback":
		return n.StatusCode == "200"
	default:
		return false
	}
}

// midtransIsClawback reports whether the status is a refund/chargeback
// arm whose unsigned transaction_status (and refund_amount) must be
// confirmed against the status API before mutating anything.
func midtransIsClawback(status string) bool {
	switch status {
	case "refund", "partial_refund", "chargeback", "partial_chargeback":
		return true
	}
	return false
}

// midtransAPIURL returns the Midtrans Core API base used for status
// confirmation. MIDTRANS_API_URL overrides; otherwise the sandbox API is
// derived when MIDTRANS_SNAP_URL points at sandbox, production otherwise.
// Either env value outside the Midtrans host allowlist (see env_url.go)
// is refused rather than silently re-pointed or fallen back from: this
// call carries the server key, and its answer authorises clawback
// mutation, so an unrecognised base fails closed. Loopback is accepted
// for test stubs.
func midtransAPIURL() (string, bool) {
	if u := strings.TrimSpace(os.Getenv("MIDTRANS_API_URL")); u != "" {
		return validatedVendorBaseURL(u, "api.midtrans.com", "api.sandbox.midtrans.com")
	}
	snapBase, ok := midtransSnapURL()
	if !ok {
		return "", false
	}
	if strings.Contains(snapBase, "sandbox") {
		return "https://api.sandbox.midtrans.com", true
	}
	return "https://api.midtrans.com", true
}

// midtransStatusResponse is the subset of GET /v2/{order_id}/status the
// clawback confirmation cross-checks. refunds[] is how partial refunds
// are itemised; refund_amount is the flat form some responses carry.
type midtransStatusResponse struct {
	TransactionID     string `json:"transaction_id"`
	OrderID           string `json:"order_id"`
	TransactionStatus string `json:"transaction_status"`
	StatusCode        string `json:"status_code"`
	GrossAmount       string `json:"gross_amount"`
	RefundAmount      string `json:"refund_amount"`
	Refunds           []struct {
		RefundAmount string `json:"refund_amount"`
	} `json:"refunds"`
}

// fetchMidtransStatus is a package-level var so tests can stub the status
// API call (mirrors createMidtransSnap).
var fetchMidtransStatus = fetchMidtransStatusHTTP

// fetchMidtransStatusHTTP calls GET {api}/v2/{order_id}/status with Basic
// auth (server key as username, empty password — Midtrans's scheme).
func fetchMidtransStatusHTTP(orderID, secret string) (midtransStatusResponse, error) {
	apiBase, ok := midtransAPIURL()
	if !ok {
		return midtransStatusResponse{}, fmt.Errorf("MIDTRANS_API_URL/MIDTRANS_SNAP_URL is not an allowed Midtrans base URL")
	}
	req, err := http.NewRequest(http.MethodGet,
		apiBase+"/v2/"+url.PathEscape(orderID)+"/status", nil)
	if err != nil {
		return midtransStatusResponse{}, fmt.Errorf("build status request: %w", err)
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Authorization", "Basic "+base64.StdEncoding.EncodeToString([]byte(secret+":")))
	// Never follow redirects: this answer is the server-side
	// confirmation that a refund/chargeback is genuine before the
	// handler mutates the subscription and records a revenue
	// adjustment, so a redirect would let whatever origin the
	// Location header names mint that confirmation (Go also retains
	// Authorization on same-domain/subdomain redirects). The Core
	// API is a fixed Midtrans address; a redirect surfaces below as
	// its 3xx status error and the clawback fails closed.
	client := outboundClient(10 * time.Second)
	resp, err := client.Do(req)
	if err != nil {
		return midtransStatusResponse{}, fmt.Errorf("status API call failed: %w", err)
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 64*1024))
	if resp.StatusCode != http.StatusOK {
		return midtransStatusResponse{}, fmt.Errorf("status API returned %d", resp.StatusCode)
	}
	var out midtransStatusResponse
	if err := json.Unmarshal(body, &out); err != nil {
		return midtransStatusResponse{}, fmt.Errorf("decode status response: %w", err)
	}
	return out, nil
}

// confirmMidtransClawback verifies a refund/chargeback notification
// against the Midtrans status API before the handler mutates the
// subscription or records a revenue adjustment. transaction_status and
// refund_amount are unsigned, so the notification alone proves nothing:
// the API must report the same status for the same order/transaction at
// the same gross amount, and for partial clawbacks the same refund
// amount. Any API error or mismatch fails closed — the handler answers
// 500 so Midtrans retries a genuine notification once the API recovers,
// while a mutated settlement never mutates. On success it returns the
// API-confirmed refund amount ("" for a full clawback the API does not
// itemise), which replaces the unsigned notification amount downstream.
func confirmMidtransClawback(n midtransNotification, secret string) (string, error) {
	if n.OrderID == "" {
		return "", fmt.Errorf("clawback notification missing order_id — cannot confirm")
	}
	st, err := fetchMidtransStatus(n.OrderID, secret)
	if err != nil {
		return "", err
	}
	if err := validateMidtransStatusIdentity(n, st); err != nil {
		return "", err
	}
	confirmed := confirmedMidtransRefundAmount(st)
	if err := validateMidtransRefundAmount(n, confirmed); err != nil {
		return "", err
	}
	return confirmed, nil
}

// validateMidtransStatusIdentity cross-checks the status API response
// against the notification's status, order, transaction, and gross
// amount. Fields the API leaves blank are not held against it.
func validateMidtransStatusIdentity(n midtransNotification, st midtransStatusResponse) error {
	if st.TransactionStatus != n.TransactionStatus {
		return fmt.Errorf("status API reports %q, notification claims %q", st.TransactionStatus, n.TransactionStatus)
	}
	if st.OrderID != "" && st.OrderID != n.OrderID {
		return fmt.Errorf("status API order %q != notification order %q", st.OrderID, n.OrderID)
	}
	if st.TransactionID != "" && n.TransactionID != "" && st.TransactionID != n.TransactionID {
		return fmt.Errorf("status API transaction %q != notification transaction %q", st.TransactionID, n.TransactionID)
	}
	if normalizeMidtransAmount(st.GrossAmount) != normalizeMidtransAmount(n.GrossAmount) {
		return fmt.Errorf("status API gross %q != notification gross %q", st.GrossAmount, n.GrossAmount)
	}
	return nil
}

// confirmedMidtransRefundAmount is the API-confirmed refund total: the
// flat field, else the sum of refunds[] ("" when neither itemises one).
func confirmedMidtransRefundAmount(st midtransStatusResponse) string {
	confirmed := strings.TrimSpace(st.RefundAmount)
	if confirmed == "" && len(st.Refunds) > 0 {
		var total int64
		for _, r := range st.Refunds {
			entry := parseMidtransGrossAmountMinor(r.RefundAmount)
			// An itemisation whose entries sum past int64 wraps to a
			// small (even plausible) total that would confirm and
			// book as the clawback. Overflow confirms nothing: a
			// partial clawback then refuses as unitemised, and a
			// full one falls back to the gross-bounded claim check
			// in validateMidtransRefundAmount.
			if entry > 0 && total > int64(^uint64(0)>>1)-entry {
				return ""
			}
			total += entry
		}
		if total > 0 {
			confirmed = fmt.Sprintf("%d", total)
		}
	}
	return confirmed
}

// validateMidtransRefundAmount refuses a partial clawback the API does
// not itemise, any claimed refund_amount the API amount contradicts,
// and any refund amount — API-confirmed or, for a full clawback the API
// does not itemise, the unsigned claim midtransCaptureAdjustment would
// book verbatim — that is not a positive amount at or below the gross
// charge. A clawback cannot return more than the charge took: booking
// more drives net revenue negative and consumes the adjustment dedup
// key, so a corrected redelivery could never repair the ledger.
func validateMidtransRefundAmount(n midtransNotification, confirmed string) error {
	partial := n.TransactionStatus == "partial_refund" || n.TransactionStatus == "partial_chargeback"
	if partial && confirmed == "" {
		return fmt.Errorf("status API does not itemise the partial %s amount — refusing to trust the unsigned refund_amount", n.TransactionStatus)
	}
	grossMinor := parseMidtransGrossAmountMinor(n.GrossAmount)
	for _, amount := range []struct{ source, value string }{
		{"status API", confirmed},
		{"notification", strings.TrimSpace(n.RefundAmount)},
	} {
		if amount.value == "" {
			continue
		}
		if minor := parseMidtransGrossAmountMinor(amount.value); minor <= 0 || minor > grossMinor {
			return fmt.Errorf("%s refund amount %q is not a positive amount at or below gross_amount %q", amount.source, amount.value, n.GrossAmount)
		}
	}
	if claimed := strings.TrimSpace(n.RefundAmount); claimed != "" && confirmed != "" &&
		normalizeMidtransAmount(claimed) != normalizeMidtransAmount(confirmed) {
		return fmt.Errorf("status API refund amount %q != notification refund_amount %q", confirmed, claimed)
	}
	return nil
}

// midtransAlreadyProvisioned reports whether this order was already
// provisioned, from persisted state: a subscription carrying this
// exact midtrans_order_id, in ANY status. The in-memory dedup forgets
// on restart and after its TTL; without this check a replayed
// settlement re-provisions and extends expiry by a full period from
// processing time — and if a refund/expire meanwhile moved the record
// to grace_period (or an admin revoked it), the replay would also
// resurrect entitlement. A genuine new payment always carries a
// fresh order_id, so no legitimate charge is blocked. Recurring
// charges carry a fresh order_id, so they never match here.
func midtransAlreadyProvisioned(app core.App, n midtransNotification) bool {
	if n.OrderID == "" {
		return false
	}
	sub, err := app.FindFirstRecordByData("subscriptions", "midtrans_order_id", n.OrderID)
	return err == nil && sub != nil
}

// midtransTransactionRecorded reports whether this transaction already
// provisioned, from the revenue ledger: midtransCaptureRevenue writes
// a revenue_events row keyed by transaction_id only AFTER provisioning
// succeeded, so a recorded row proves the charge already minted. This
// covers the replay the order check cannot — an old order replayed
// after a renewal overwrote midtrans_order_id on the subscription.
// Best-effort: a ledger read failure reports false and provisioning
// proceeds (its own idempotency still applies), never a false
// duplicate that would swallow a paid charge.
func midtransTransactionRecorded(app core.App, transactionID string) bool {
	if transactionID == "" {
		return false
	}
	rows, err := app.FindRecordsByFilter("revenue_events",
		"provider = {:provider} && event_id = {:event_id}", "", 1, 0,
		map[string]any{"provider": "midtrans", "event_id": transactionID})
	return err == nil && len(rows) > 0
}

// ── Webhook handler ──────────────────────────────────────────────────

func handleMidtransWebhook(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		// Cap the body: notifications are small, but an oversized payload
		// must not pin memory (mirrors the other handlers' caps).
		e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, 256*1024)
		rawBody, err := io.ReadAll(e.Request.Body)
		if err != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "failed to read body"})
		}

		secret := midtransServerKey()
		if secret == "" {
			log.Printf("midtrans webhook: MIDTRANS_SERVER_KEY not configured")
			return e.JSON(http.StatusServiceUnavailable, map[string]any{
				"error": "midtrans webhook is not configured",
			})
		}

		// Non-strict parse: ignore unknown fields (Midtrans adds fields).
		var n midtransNotification
		if err := json.Unmarshal(rawBody, &n); err != nil {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "malformed JSON"})
		}
		if n.TransactionID == "" {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "missing transaction_id"})
		}
		if !verifyMidtransSignature(n, secret) {
			log.Printf("midtrans webhook: invalid signature (transaction=%s order=%s)", n.TransactionID, n.OrderID)
			return e.JSON(http.StatusUnauthorized, map[string]any{"error": "invalid signature"})
		}
		// Replay protection: only deduplicate SUCCESSFUL charge notifications
		// (settlement / capture).  Refund / cancel / expire / deny
		// notifications reuse the same transaction_id but carry a different
		// status, so they must NOT be treated as duplicates.
		switch {
		case midtransChargeSucceeded(n):
			if !midtransDedup.claim(n.TransactionID) {
				log.Printf("midtrans webhook: duplicate transaction_id=%s order=%s ignored", n.TransactionID, n.OrderID)
				return e.JSON(http.StatusOK, map[string]any{"status": "duplicate"})
			}
			// A panic in provisioning must not wedge the claim
			// forever; after remember this is a no-op.
			defer midtransDedup.release(n.TransactionID)
			if midtransAlreadyProvisioned(app, n) || midtransTransactionRecorded(app, n.TransactionID) {
				midtransDedup.remember(n.TransactionID)
				log.Printf("midtrans webhook: duplicate transaction_id=%s order=%s ignored", n.TransactionID, n.OrderID)
				return e.JSON(http.StatusOK, map[string]any{"status": "duplicate"})
			}
			if err := midtransProvision(app, n); err != nil {
				midtransDedup.release(n.TransactionID)
				log.Printf("midtrans webhook: provisioning failed for transaction=%s: %v", n.TransactionID, err)
				return e.JSON(http.StatusInternalServerError, map[string]any{
					"error": "provisioning failed",
				})
			}
			// Record only after provisioning succeeded: a 500 above makes
			// Midtrans retry, and that retry must re-enter provisioning.
			midtransDedup.remember(n.TransactionID)
			// Revenue capture (best-effort, logged only).
			midtransCaptureRevenue(app, n)
			return e.JSON(http.StatusOK, map[string]any{"status": "ok"})

		case midtransChargeFailed(n):
			// Refund/chargeback arms carry unsigned status/amount fields:
			// confirm against the status API first, fail closed (500 so
			// Midtrans retries) on any error or mismatch.
			if midtransIsClawback(n.TransactionStatus) {
				confirmedAmount, err := confirmMidtransClawback(n, secret)
				if err != nil {
					log.Printf("midtrans webhook: %s for order %s not confirmed by status API, refusing to mutate: %v", n.TransactionStatus, n.OrderID, err)
					return e.JSON(http.StatusInternalServerError, map[string]any{
						"error": "clawback not confirmed",
					})
				}
				if confirmedAmount != "" {
					n.RefundAmount = confirmedAmount
				}
			}
			if err := midtransSetGrace(app, n); err != nil {
				log.Printf("midtrans webhook: grace update failed for transaction=%s: %v", n.TransactionID, err)
				return e.JSON(http.StatusInternalServerError, map[string]any{
					"error": "update failed",
				})
			}
			// Revenue adjustment (best-effort): a refund / partial refund
			// reduces the keepable gross — record it so the dashboard can
			// show the operator how much was clawed back.
			midtransCaptureAdjustment(app, n)
			return e.JSON(http.StatusOK, map[string]any{"status": "ok"})

		default:
			// pending / authorize / challenge — acknowledge so Midtrans
			// doesn't retry events that need no action.
			log.Printf("midtrans webhook: transaction_status=%s (transaction=%s) acknowledged",
				n.TransactionStatus, n.TransactionID)
			return e.JSON(http.StatusOK, map[string]any{"status": "ok"})
		}
	}
}

// midtransProvision handles a settled charge: resolve what was bought
// (checkout intent, G4#2), mint (or refresh) the license key, and create
// (or update) the RSA-signed subscription — the same records the Paddle
// webhook writes, so the POS sees identical signed payloads. Every
// settled charge that mints emails the key once (buyer-initiated).
func midtransProvision(app core.App, n midtransNotification) error {
	intent, err := findMidtransCheckoutIntent(app, n.OrderID)
	if err != nil {
		return err
	}

	var (
		tenant               *core.Record
		tier, period, bundle string
		email                string
	)
	if intent != nil {
		// Intent-authoritative path: tier/period/bundle/tenant come from
		// the record checkout persisted; the notification only proves
		// payment (signature already verified) at the exact amount.
		tenant, err = app.FindRecordById("tenants", intent.TenantID)
		if err != nil {
			return fmt.Errorf("checkout intent tenant %s for order %s not found: %w", intent.TenantID, n.OrderID, err)
		}
		email = tenant.GetString("email")
		if err := intent.verifyAgainstNotification(n, email); err != nil {
			return err
		}
		tier, period, bundle = intent.Tier, intent.Period, intent.Bundle
	} else {
		// No intent. Only a recurring charge on a KNOWN subscription
		// (or a re-delivery of an already-provisioned order) may proceed,
		// via the legacy amount map — it refreshes an existing licence
		// and can never mint a new one. Anything else fails safe: no
		// licence, explicit log, 500 so Midtrans retries and the
		// operator sees it. No legacy amount-map minting fallback: this
		// landed before the first charge, so no in-flight order
		// predates intents (see midtrans_checkout_intent.go).
		if _, keyErr := findMidtransKey(app, n); keyErr != nil {
			if _, subErr := findMidtransSubscription(app, n); subErr != nil {
				log.Printf("midtrans webhook: REFUSING to mint for order %s (transaction %s, amount %s): no checkout intent and no known subscription — amount-as-identity is retired; if this order was genuinely sold, write its midtrans_checkout_intents row and let the retry provision",
					n.OrderID, n.TransactionID, n.GrossAmount)
				return fmt.Errorf("no checkout intent for order %s and no known subscription — refusing to mint from amount alone", n.OrderID)
			}
		}
		email = strings.TrimSpace(n.CustomField2)
		if email == "" {
			return fmt.Errorf("cannot resolve buyer email for transaction %s (custom_field2 empty — checkout must embed it)", n.OrderID)
		}
		tier, period, bundle, err = midtransTierForNotification(n)
		if err != nil {
			return err
		}
		tenant, err = upsertTenantByEmail(app, email, "", "midtrans")
		if err != nil {
			return err
		}
	}

	startsAt := time.Now().UTC().Format(time.RFC3339)
	expiresAt := midtransChargeExpiry(period).Format(time.RFC3339)

	// Serialize the write phase on the tenant lock (see the lock
	// discipline note in paddle_webhook.go): concurrent settlements
	// for the same tenant mint one key/subscription instead of two,
	// and the subscription save cannot overwrite a tenant-locked
	// admin/pause write. The receipt email is sent after the lock is
	// released (SMTP must not block the tenant), but still whenever
	// a key was minted, even if the subscription save then fails.
	receiptKey, err := func() (string, error) {
		unlockTenant := tenantLocks.lock(tenant.Id)
		defer unlockTenant()
		return midtransProvisionLocked(app, n, intent, tenant, tier, bundle, startsAt, expiresAt)
	}()
	if receiptKey != "" {
		// Non-fatal: a failed receipt must not fail provisioning.
		if mailErr := sendReceiptEmail(email, receiptKey, tier, expiresAt); mailErr != nil {
			log.Printf("midtrans webhook: receipt email to %q failed (non-fatal): %v", maskEmail(email), mailErr)
		}
	}
	return err
}

// midtransProvisionLocked is midtransProvision's write phase, run
// under the tenant lock. It returns the minted key when a receipt
// email is due, else "".
func midtransProvisionLocked(app core.App, n midtransNotification, intent *midtransCheckoutIntent, tenant *core.Record, tier, bundle, startsAt, expiresAt string) (string, error) {
	receiptKey, bundle, err := midtransMintOrRefreshKey(app, n, tier, bundle, expiresAt)
	if err != nil {
		return "", err
	}
	if err := midtransUpsertSubscription(app, n, intent, tenant, tier, bundle, startsAt, expiresAt); err != nil {
		return receiptKey, err
	}
	return receiptKey, nil
}

// midtransMintOrRefreshKey is midtransProvisionLocked's key phase:
// mint a fresh license key for a first charge, or refresh tier/expiry
// on the existing one. It returns the receipt key ("" on refresh) and
// the bundle after the persisted-bundle fallback.
func midtransMintOrRefreshKey(app core.App, n midtransNotification, tier, bundle, expiresAt string) (string, string, error) {
	receiptKey := ""

	// ── Mint or refresh the license key ───────────────────────
	// Idempotent: keyed by subscription (recurring charges refresh the same
	// key); a first charge without a subscription_id yet is keyed by order.
	keyRecord, err := findMidtransKey(app, n)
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
		keyRecord.Set("midtrans_sub_id", n.SubscriptionID)
		keyRecord.Set("midtrans_order_id", n.OrderID)
		keyRecord.Set("payment_provider", "midtrans")
		if saveErr := app.Save(keyRecord); saveErr != nil {
			return "", bundle, fmt.Errorf("failed to save license key for transaction %s: %w", n.OrderID, saveErr)
		}
		log.Printf("midtrans webhook: minted key %q (tier=%s, bundle=%s) for order %s", maskLicenseKey(key), tier, bundle, n.OrderID)
		receiptKey = key
	} else {
		// Refresh tier/expiry on the existing key (renewal / re-delivery),
		// under the per-key lock on the freshly re-fetched row so a
		// concurrent activation/add-on write is not overwritten.
		// A recurring-charge notification may not echo custom_field4, so the
		// bundle falls back to what was persisted at mint — a bundle the
		// customer is still paying for must survive renewals. When the price
		// map resolves a bundle for the charged amount it wins (plan change).
		freshKey, unlockKey, lockErr := lockWebhookLicenseKey(app, keyRecord)
		if lockErr != nil {
			return "", bundle, fmt.Errorf("failed to refresh license key for order %s: %w", n.OrderID, lockErr)
		}
		if bundle == "" {
			bundle = freshKey.GetString("bundle_id")
		}
		freshKey.Set("tier_key", tier)
		freshKey.Set("expires_at", expiresAt)
		freshKey.Set("midtrans_order_id", n.OrderID)
		if n.SubscriptionID != "" {
			freshKey.Set("midtrans_sub_id", n.SubscriptionID)
		}
		saveErr := app.Save(freshKey)
		unlockKey()
		if saveErr != nil {
			return "", bundle, fmt.Errorf("failed to refresh license key for order %s: %w", n.OrderID, saveErr)
		}
	}
	return receiptKey, bundle, nil
}

// midtransUpsertSubscription is midtransProvisionLocked's
// subscription phase: sign the payload, upsert the subscriptions
// record, and mark the checkout intent settled.
func midtransUpsertSubscription(app core.App, n midtransNotification, intent *midtransCheckoutIntent, tenant *core.Record, tier, bundle, startsAt, expiresAt string) error {
	// ── Upsert the RSA-signed subscription ────────────────────
	// The signed payload carries the bundle-widened allowed types, so the
	// POS trusts the same payload shape regardless of how the bundle got
	// there (checkout webhook or trial activation).
	maxStores, maxPOS, allowedTypes := tierQuotas(tier, bundle)
	graceUntil := calculateGraceUntil(tier, mustParseTime(expiresAt)).Format(time.RFC3339)
	payload := SubscriptionPayload{
		TenantID:        tenant.Id,
		TierKey:         tier,
		Status:          "active",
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

	subRecord, err := findMidtransSubscription(app, n)
	if err != nil {
		subColl, collErr := app.FindCollectionByNameOrId("subscriptions")
		if collErr != nil {
			return fmt.Errorf("subscriptions collection not found: %w", collErr)
		}
		subRecord = core.NewRecord(subColl)
		subRecord.Set("midtrans_sub_id", n.SubscriptionID)
		subRecord.Set("midtrans_order_id", n.OrderID)
	}
	// Keep the persisted order/subscription identity current on
	// renewals too: the replay guard keys on midtrans_order_id, and a
	// stale first-order value would leave the latest charge's replay
	// to the revenue ledger alone.
	subRecord.Set("midtrans_order_id", n.OrderID)
	if n.SubscriptionID != "" {
		subRecord.Set("midtrans_sub_id", n.SubscriptionID)
	}
	subRecord.Set("payment_provider", "midtrans")
	subRecord.Set("bundle_id", bundle)
	subRecord.Set("tenant_id", []string{tenant.Id})
	subRecord.Set("tier_key", tier)
	subRecord.Set("status", "active")
	subRecord.Set("starts_at", startsAt)
	subRecord.Set("expires_at", expiresAt)
	subRecord.Set("grace_until", graceUntil)
	subRecord.Set("max_stores", maxStores)
	subRecord.Set("max_pos_instances", maxPOS)
	if b, err := json.Marshal(allowedTypes); err == nil {
		subRecord.Set("allowed_types", string(b))
	}
	subRecord.Set("signed_payload", payloadStr)
	subRecord.Set("signature", signature)
	if err := app.Save(subRecord); err != nil {
		return fmt.Errorf("failed to save subscription for order %s: %w", n.OrderID, err)
	}
	log.Printf("midtrans webhook: provisioned subscription (tier=%s, expires=%s) for order %s", tier, expiresAt, n.OrderID)
	if intent != nil {
		markMidtransIntentSettled(app, intent, n.TransactionID)
	}
	return nil
}

// midtransChargeExpiry extends from the charge time by the plan period
// (Midtrans notifications don't carry the billing period — it lives in the
// price map). Defaults to yearly.
func midtransChargeExpiry(period string) time.Time {
	now := time.Now().UTC()
	switch period {
	case "month":
		return now.AddDate(0, 1, 0)
	case "year":
		return now.AddDate(1, 0, 0)
	default:
		return now.AddDate(1, 0, 0)
	}
}

// findMidtransKey locates the license key a notification refers to: by
// subscription when present (recurring charges share it), else by order.
// Returns an error when neither matches (the caller then mints).
func findMidtransKey(app core.App, n midtransNotification) (*core.Record, error) {
	if n.SubscriptionID != "" {
		if r, err := app.FindFirstRecordByData("license_keys", "midtrans_sub_id", n.SubscriptionID); err == nil {
			return r, nil
		}
	}
	if n.OrderID != "" {
		if r, err := app.FindFirstRecordByData("license_keys", "midtrans_order_id", n.OrderID); err == nil {
			return r, nil
		}
	}
	return nil, fmt.Errorf("no license key for subscription %q / order %q", n.SubscriptionID, n.OrderID)
}

// findMidtransSubscription locates the subscriptions record a notification
// refers to, mirroring findMidtransKey.
func findMidtransSubscription(app core.App, n midtransNotification) (*core.Record, error) {
	if n.SubscriptionID != "" {
		if r, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", n.SubscriptionID); err == nil {
			return r, nil
		}
	}
	if n.OrderID != "" {
		if r, err := app.FindFirstRecordByData("subscriptions", "midtrans_order_id", n.OrderID); err == nil {
			return r, nil
		}
	}
	return nil, fmt.Errorf("no subscription for subscription %q / order %q", n.SubscriptionID, n.OrderID)
}

// midtransSetGrace handles failed charges: the customer keeps access
// through the paid period, so the subscription moves to grace_period with
// grace_until at the current expires_at — mirroring paddleSetGrace.
func midtransSetGrace(app core.App, n midtransNotification) error {
	subRecord, err := findMidtransSubscription(app, n)
	if err != nil {
		log.Printf("midtrans webhook: %s for unknown order=%s (no local record)", n.TransactionStatus, n.OrderID)
		return nil
	}
	// Serialize on the tenant lock and mutate the freshly re-fetched
	// row (see the lock discipline note in paddle_webhook.go).
	subRecord, unlockTenant, err := lockWebhookSubscription(app, subRecord)
	if err != nil {
		return fmt.Errorf("failed to reload subscription for order %s: %w", n.OrderID, err)
	}
	defer unlockTenant()
	// Mirror paddleDowngradeSubscription: terminal records
	// (expired/revoked/paused-by-admin) are left untouched so a late
	// failure/clawback notification cannot resurrect entitlement as
	// grace_period through the old paid period.
	switch subRecord.GetString("status") {
	case "active", "grace_period":
	default:
		log.Printf("midtrans webhook: %s for subscription in status %q (order %s) — leaving untouched",
			n.TransactionStatus, subRecord.GetString("status"), n.OrderID)
		return nil
	}

	graceUntil := subRecord.GetString("expires_at")
	// Monotonic: a repeated/late failure never extends an existing
	// grace_until (e.g. one an earlier clawback or an admin shortened).
	if subRecord.GetString("status") == "grace_period" {
		if existing := subRecord.GetDateTime("grace_until").Time(); !existing.IsZero() {
			if expires := subRecord.GetDateTime("expires_at").Time(); !expires.IsZero() && existing.Before(expires) {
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
		return fmt.Errorf("failed to sign grace subscription: %w", err)
	}
	subRecord.Set("signed_payload", payloadStr)
	subRecord.Set("signature", signature)
	if err := app.Save(subRecord); err != nil {
		return fmt.Errorf("failed to save grace subscription for order %s: %w", n.OrderID, err)
	}
	log.Printf("midtrans webhook: %s -> grace_period for order %s (grace_until=%s)", n.TransactionStatus, n.OrderID, graceUntil)
	return nil
}

// midtransCaptureRevenue records a settled Midtrans charge as a
// revenue_events row (revenue-data-pipeline-plan.md Phase C). Best-effort:
// failures are logged, never returned (the webhook already 200'd).
func midtransCaptureRevenue(app core.App, n midtransNotification) {
	// G4#2: the checkout intent is the tier/tenant authority when one
	// exists (a discounted amount resolves in no price map); the legacy
	// email + amount-map resolution covers recurring charges.
	intent, intentErr := findMidtransCheckoutIntent(app, n.OrderID)
	if intentErr != nil {
		log.Printf("midtrans revenue: checkout intent lookup failed for order %s: %v", n.OrderID, intentErr)
	}
	var tenant *core.Record
	tier := ""
	if intent != nil {
		tier = intent.Tier
		if rec, err := app.FindRecordById("tenants", intent.TenantID); err == nil {
			tenant = rec
		}
	}
	if tenant == nil {
		email := strings.TrimSpace(n.CustomField2)
		if email == "" {
			return
		}
		rec, err := app.FindFirstRecordByData("tenants", "email", email)
		if err != nil {
			log.Printf("midtrans revenue: tenant not found for email=%s (transaction=%s): %v", maskEmail(email), n.TransactionID, err)
			return
		}
		tenant = rec
	}
	// LSE-7: gross_amount is parsed to i64 whole rupiah (minor units).
	amountIDRMinor := parseMidtransGrossAmountMinor(n.GrossAmount)
	if amountIDRMinor <= 0 {
		return
	}
	if tier == "" {
		tier, _, _, _ = midtransTierForNotification(n)
	}
	notes := "payment_type=" + n.PaymentType
	if n.SubscriptionID != "" {
		notes += " subscription_id=" + n.SubscriptionID
	}
	if _, err := saveRevenueEvent(app, revenueEvent{
		Provider:          "midtrans",
		EventID:           n.TransactionID,
		TenantID:          tenant.Id,
		TierKey:           tier,
		NativeAmountMinor: amountIDRMinor,
		NativeCurrency:    "IDR",
		SubscriptionID:    n.SubscriptionID,
		Notes:             notes,
	}); err != nil {
		log.Printf("midtrans revenue: failed to record transaction=%s: %v", n.TransactionID, err)
	}
}

// midtransCaptureAdjustment records a Midtrans refund / partial refund as
// a revenue_adjustments row (Phase D of the revenue pipeline). Best-effort:
// failures are logged, never returned (the webhook already 200'd). Only
// genuine claw-backs count — cancel/expire/deny notifications move the
// subscription to grace but never charged, so they must NOT be recorded as
// adjustments.
func midtransCaptureAdjustment(app core.App, n midtransNotification) {
	kind := ""
	switch n.TransactionStatus {
	case "refund":
		kind = "refund"
	case "partial_refund":
		kind = "partial_refund"
	case "chargeback", "partial_chargeback":
		kind = "chargeback"
	default:
		return // not a claw-back
	}
	// Refund amount: prefer the notification's refund_amount when present,
	// else the full gross (full refunds don't always carry a separate
	// field). A partial refund without a refund_amount can't be quantified
	// honestly — skip it instead of overstating the claw-back.
	amountStr := strings.TrimSpace(n.RefundAmount)
	if amountStr == "" && (n.TransactionStatus == "partial_refund" || n.TransactionStatus == "partial_chargeback") {
		log.Printf("midtrans adjustment: %s without refund_amount (transaction=%s) — skipping", n.TransactionStatus, n.TransactionID)
		return
	}
	if amountStr == "" {
		amountStr = n.GrossAmount
	}
	amountIDRMinor := parseMidtransGrossAmountMinor(amountStr)
	if amountIDRMinor <= 0 {
		return
	}
	tenantID := ""
	email := strings.TrimSpace(n.CustomField2)
	if email != "" {
		if tenant, err := app.FindFirstRecordByData("tenants", "email", email); err == nil && tenant != nil {
			tenantID = tenant.Id
		}
	}
	notes := "payment_type=" + n.PaymentType
	if n.OrderID != "" {
		notes += " order_id=" + n.OrderID
	}
	if n.SubscriptionID != "" {
		notes += " subscription_id=" + n.SubscriptionID
	}
	if _, err := saveRevenueAdjustment(app, revenueAdjustment{
		Provider:          "midtrans",
		EventID:           midtransAdjustmentEventID(kind, n.TransactionID),
		TenantID:          tenantID,
		Kind:              kind,
		NativeAmountMinor: amountIDRMinor,
		NativeCurrency:    "IDR",
		Notes:             notes,
	}); err != nil {
		log.Printf("midtrans adjustment: failed to record transaction=%s: %v", n.TransactionID, err)
	}
}

// verifyMidtransConfig is the boot-time webhook gate (called from main
// before the server starts serving). It fails fast when the Midtrans
// webhook is configured to answer 503/500 on every event instead of
// provisioning purchases — mirroring verifyPaddleConfig.
func verifyMidtransConfig() error {
	if midtransServerKey() == "" {
		log.Printf("WARNING: MIDTRANS_SERVER_KEY not set — Midtrans webhook and Snap checkout are disabled (the server starts without them; set the key to enable Midtrans payments)")
		return nil
	}
	m, err := midtransPriceTiers()
	if err != nil {
		return err
	}
	log.Printf("Midtrans webhook config verified: %d amount→tier mapping(s)", len(m))
	return nil
}
