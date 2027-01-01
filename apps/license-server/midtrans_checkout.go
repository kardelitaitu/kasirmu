package main

// Midtrans Snap checkout endpoint (ADR #39 D1) — the Indonesian billing
// path. The website's id-locale pricing button calls POST
// /api/v1/midtrans/snap (session-authed, register-first) to build a Snap
// charge for a tier + billing period; the endpoint returns the snap token
// the page hands to Snap.js. The tier's fixed IDR gross_amount comes from
// MIDTRANS_PRICE_TIERS, so a tampered client amount can't mint a higher
// tier. Before calling Snap the endpoint persists a checkout-intent
// record (tier/period/bundle/amount/tenant keyed by order_id, G4#2) —
// that record, not the amount, is what the webhook provisions from. The
// buyer email is the session tenant's, embedded in custom_field2 as an
// echo the webhook cross-checks against the intent tenant.
//
// Env vars:
//
//	MIDTRANS_SERVER_KEY  (required) — server key (Basic auth to Snap API)
//	MIDTRANS_SNAP_URL    (default https://app.midtrans.com) — API base
//
// This IS a web endpoint: it enforces the web CORS allowlist + session
// auth like /api/v1/web/* (the browser calls it).

import (
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// midtransSnapPath is the route registered in main.go.
const midtransSnapPath = "/api/v1/midtrans/snap"

// midtransSnapCharge is what the Snap API needs to create a token.
type midtransSnapCharge struct {
	OrderID     string
	GrossAmount string
	TierKey     string
	Period      string
	Bundle      string
	Email       string
}

// midtransSnapResult is the token + redirect the website hands to Snap.js.
type midtransSnapResult struct {
	Token       string
	RedirectURL string
}

// midtransSnapURL returns the Snap API base (default production). An
// env value outside the Midtrans host allowlist (see env_url.go) is
// refused: the request carries the server key and the buyer email, so
// a re-pointed base must fail closed, never receive them. Loopback is
// accepted for local fakes and test stubs.
func midtransSnapURL() (string, bool) {
	u := strings.TrimSpace(os.Getenv("MIDTRANS_SNAP_URL"))
	if u == "" {
		return "https://app.midtrans.com", true
	}
	return validatedVendorBaseURL(u, "app.midtrans.com", "app.sandbox.midtrans.com")
}

// midtransPublishedAmounts is the published IDR price book (website id
// pricing content; yearly = exactly 10x monthly, owner ruling
// 2026-12-25). Checkout charges only amounts that agree with it: a
// stale MIDTRANS_PRICE_TIERS entry (the documented map long carried
// 500000 for plus:year against a Rp490.000 display) must fail safe —
// refuse the charge — rather than bill a different amount than shown.
// This is the Midtrans analogue of Paddle's placeholder fail-safe.
// Webhook provisioning deliberately does NOT consult this map, so
// historical charges at superseded amounts still provision/renew.
// Price changes update this map and the website together.
var midtransPublishedAmounts = map[string]string{
	"plus:month:":                   "49000",
	"plus:year:":                    "490000",
	"plus:month:restaurant_starter": "75000",
	"plus:year:restaurant_starter":  "750000",
	"pro:month:":                    "99000",
	"pro:year:":                     "990000",
	"premium:month:":                "399000",
	"premium:year:":                 "3990000",
}

// midtransAmountForTier resolves the fixed IDR gross_amount for a
// tier + period (+ optional bundle) from MIDTRANS_PRICE_TIERS (the reverse
// of the webhook's amount→tier lookup). Returns ("", false) when the
// tier/period/bundle combination isn't mapped — the checkout then answers
// 400: a misconfigured map must not mint an unbilled tier.
func midtransAmountForTier(tier, period, bundle string) (string, bool) {
	// Normalize the website's BillingPeriod vocabulary (monthly/yearly) to
	// the price map's plan-period vocabulary (month/year).
	period = normalizeBillingPeriod(period)
	bundle = normalizeBundleID(bundle)
	m, err := midtransPriceTiers()
	if err != nil {
		return "", false
	}
	published, known := midtransPublishedAmounts[tier+":"+period+":"+bundle]
	if !known {
		return "", false
	}
	// Scan every entry: a grandfathered amount for the same
	// tier:period:bundle may coexist with the published one (the
	// webhook still honours it for renewals), and map iteration
	// order must not decide whether checkout charges or refuses.
	// Only the published amount is ever charged; a map carrying
	// ONLY a stale amount still fails safe.
	for amount, entry := range m {
		t, rest, _ := strings.Cut(entry, ":")
		p, b, _ := strings.Cut(rest, ":")
		if t == tier && p == period && b == bundle && amount == published {
			return amount, true
		}
	}
	return "", false
}

// midtransBundleItemSuffix returns the Snap item-name suffix for a bundle
// (" + Restaurant Starter", or "" for no bundle) so the buyer sees what
// they're paying for in the Snap UI.
func midtransBundleItemSuffix(bundle string) string {
	switch normalizeBundleID(bundle) {
	case "restaurant_starter":
		return " + Restaurant Starter"
	default:
		return ""
	}
}

// midtransOrderID builds a unique order id for a charge:
// OZ-<TIER>-<unix>-<hex rand>. The webhook keys provisioning on this until
// the subscription's first charge carries a subscription_id.
func midtransOrderID(tier string) string {
	b := make([]byte, 8)
	if _, err := rand.Read(b); err != nil {
		// Order ids key webhook provisioning; a predictable fallback
		// (zero suffix + unix second) is guessable. Fail loud instead.
		log.Fatalf("crypto/rand.Read failed: %v — cannot generate order id", err)
	}
	return fmt.Sprintf("OZ-%s-%d-%x", strings.ToUpper(tier), time.Now().Unix(), b)
}

// createMidtransSnap is a package-level var so tests can stub the Snap API
// call (mirrors fetchPaddleCustomer / sendOTPEmail).
var createMidtransSnap = createMidtransSnapHTTP

// midtransSnapTimeout bounds the outgoing Snap call so a hung Midtrans
// API cannot hold a checkout handler goroutine indefinitely. A var so
// tests can shorten it; production never reassigns it.
var midtransSnapTimeout = 10 * time.Second

// createMidtransSnapHTTP calls the Midtrans Snap API
// (POST {base}/snap/v1/transactions, Basic auth with the server key) and
// returns the snap token + redirect URL.
func createMidtransSnapHTTP(charge midtransSnapCharge) (midtransSnapResult, error) {
	key := midtransServerKey()
	if key == "" {
		return midtransSnapResult{}, fmt.Errorf("MIDTRANS_SERVER_KEY not configured")
	}
	payload := map[string]any{
		"transaction_details": map[string]any{
			"order_id":     charge.OrderID,
			"gross_amount": charge.GrossAmount,
		},
		"item_details": []map[string]any{{
			"id":       charge.TierKey + "-" + charge.Period,
			"price":    charge.GrossAmount,
			"quantity": 1,
			"name":     "kasir.mu " + strings.ToUpper(charge.TierKey) + " (" + charge.Period + ")" + midtransBundleItemSuffix(charge.Bundle),
		}},
		"customer_details": map[string]any{
			"email": charge.Email,
		},
		"custom_field1": charge.TierKey,
		"custom_field2": charge.Email,
		"custom_field3": charge.Period,
		// custom_field4 = bundle_id (C3.2): the webhook cross-checks it
		// against the price map, so it only labels what the amount paid for.
		"custom_field4": charge.Bundle,
		// Local methods first: QRIS is the Phase 2 headline, then VAs,
		// e-wallets, and cards as a fallback.
		"enabled_payments": []string{
			"qris", "bank_transfer", "echannel", "gopay", "shopeepay", "credit_card",
		},
		"credit_card": map[string]any{"secure": true},
	}
	raw, err := json.Marshal(payload)
	if err != nil {
		return midtransSnapResult{}, fmt.Errorf("failed to marshal snap charge: %w", err)
	}
	snapBase, ok := midtransSnapURL()
	if !ok {
		return midtransSnapResult{}, fmt.Errorf("MIDTRANS_SNAP_URL is not an allowed Midtrans Snap base URL")
	}
	req, err := http.NewRequest(http.MethodPost, snapBase+"/snap/v1/transactions", strings.NewReader(string(raw)))
	if err != nil {
		return midtransSnapResult{}, fmt.Errorf("failed to build snap request: %w", err)
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Authorization", "Basic "+base64.StdEncoding.EncodeToString([]byte(key+":")))

	// Never follow redirects: the request carries the server key
	// (Basic auth) and the buyer email/order payload for the
	// configured Snap API only, and Go re-sends the body on 307/308
	// (strings.Reader sets GetBody) — following one would hand that
	// payload to whatever origin the Location header names, and a
	// token minted there would be handed to the buyer as if Midtrans
	// issued it. The Snap API is a fixed Midtrans address; a redirect
	// surfaces below as its 3xx status error.
	client := outboundClient(midtransSnapTimeout)
	resp, err := client.Do(req)
	if err != nil {
		return midtransSnapResult{}, fmt.Errorf("snap API call failed: %w", err)
	}
	defer resp.Body.Close()
	respBody, _ := io.ReadAll(io.LimitReader(resp.Body, 64*1024))
	if resp.StatusCode != http.StatusOK && resp.StatusCode != http.StatusCreated {
		return midtransSnapResult{}, fmt.Errorf("snap API returned %d: %s", resp.StatusCode, strings.TrimSpace(string(respBody)))
	}
	var out struct {
		Token       string `json:"token"`
		RedirectURL string `json:"redirect_url"`
	}
	if err := json.Unmarshal(respBody, &out); err != nil {
		return midtransSnapResult{}, fmt.Errorf("failed to decode snap response: %w", err)
	}
	if out.Token == "" {
		return midtransSnapResult{}, fmt.Errorf("snap API returned no token")
	}
	return midtransSnapResult{Token: out.Token, RedirectURL: out.RedirectURL}, nil
}

// handleMidtransSnap implements POST /api/v1/midtrans/snap. Session auth
// mirrors handleMe: the browser sends the register-first session token,
// and the buyer email comes from the tenant record — never from the
// request body, so a buyer can't attach a charge to someone else's email.
// Tenant status is rechecked at checkout: a session issued while active
// must not start a paid checkout after the tenant is suspended/revoked
// (every other session door rechecks; taking money for a licence the
// account cannot activate is the failure refused here).
func handleMidtransSnap(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		if !webOriginAllowed(e) {
			return e.JSON(http.StatusForbidden, map[string]any{
				"error": "origin not allowed",
			})
		}

		token, err := extractBearerToken(e)
		if err != nil {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "missing or invalid session token",
			})
		}
		tenantID := webOtpStore.getSession(hashWebToken(token))
		if tenantID == "" {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "invalid or expired session",
			})
		}
		tenant, err := app.FindRecordById("tenants", tenantID)
		if err != nil || tenant.GetString("status") != "active" {
			return e.JSON(http.StatusUnauthorized, map[string]any{
				"error": "invalid or expired session",
			})
		}

		var req struct {
			TierKey string `json:"tier_key"`
			Period  string `json:"period"`
			Bundle  string `json:"bundle"`
		}
		fields, ok := decodeStrictJSONBodyFields(http.MaxBytesReader(e.Response, e.Request.Body, 16*1024), &req, "tier_key", "period", "bundle")
		if !ok {
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "malformed JSON"})
		}
		tier := strings.ToLower(strings.TrimSpace(req.TierKey))
		period := strings.ToLower(strings.TrimSpace(req.Period))
		if _, present := fields["period"]; present && period == "" {
			// A present null/blank period is not the omitted shape
			// below: it names the field and gives it no value, and
			// decoding it to "" took the yearly default -- a
			// checkout whose period failed to serialise charged
			// the yearly amount and persisted a yearly intent.
			// The website producer always sends monthly/yearly.
			return e.JSON(http.StatusBadRequest, map[string]any{"error": "period must not be null or blank (omit it for the yearly default)"})
		}
		bundle := normalizeBundleID(req.Bundle)
		if period == "" {
			period = "year"
		}

		amount, ok := midtransAmountForTier(tier, period, bundle)
		if !ok {
			return e.JSON(http.StatusBadRequest, map[string]any{
				"error": fmt.Sprintf("tier %q (%s, bundle=%s) is not mapped in MIDTRANS_PRICE_TIERS at the published amount", tier, period, bundle),
			})
		}

		orderID := midtransOrderID(tier)
		// G4#2: persist the checkout intent BEFORE Snap. If this fails,
		// refuse the checkout — a payable order without an intent is an
		// order the webhook will fail safe on, i.e. a buyer who paid
		// and got no licence.
		if err := createMidtransCheckoutIntent(app, orderID, tenant.Id, tier, period, bundle, amount); err != nil {
			log.Printf("midtrans snap: checkout intent persistence failed for tenant %q order %s: %v", maskEmail(tenant.GetString("email")), orderID, err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "checkout could not be recorded",
			})
		}
		result, err := createMidtransSnap(midtransSnapCharge{
			OrderID:     orderID,
			GrossAmount: amount,
			TierKey:     tier,
			Period:      period,
			Bundle:      bundle,
			Email:       tenant.GetString("email"),
		})
		if err != nil {
			log.Printf("midtrans snap: token creation failed for tenant %q: %v", maskEmail(tenant.GetString("email")), err)
			return e.JSON(http.StatusBadGateway, map[string]any{
				"error": "checkout provider error",
			})
		}
		return e.JSON(http.StatusOK, map[string]any{
			"token":        result.Token,
			"redirect_url": result.RedirectURL,
			"order_id":     orderID,
			"amount":       amount,
		})
	}
}
