package main

// Checkout-intent tests (G4#2, owner ruling 2026-12-25 option C): the
// server persists what a Snap checkout is FOR — tier/period/bundle/amount/
// tenant keyed by order_id — BEFORE calling Snap, and the webhook resolves
// the licence from that record. Amount stops being the tier's identity
// (a discounted amount that appears in no price map must still mint the
// intended tier), and a settled charge with no intent and no known
// subscription must mint nothing.

import (
	"encoding/json"
	"net/http"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// seedMidtransCheckoutIntent persists an intent exactly as the Snap
// checkout endpoint does, for webhook tests that start at settlement.
// The tenant is upserted by email first (register-first checkout means
// the tenant already exists when the intent is written).
func seedMidtransCheckoutIntent(t *testing.T, app *tests.TestApp, orderID, tier, period, bundle, amount, email string) {
	t.Helper()
	tenant, err := upsertTenantByEmail(app, email, "", "midtrans")
	if err != nil {
		t.Fatalf("seed intent tenant %q: %v", email, err)
	}
	coll, err := app.FindCollectionByNameOrId("midtrans_checkout_intents")
	if err != nil {
		t.Fatalf("midtrans_checkout_intents collection missing: %v", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("order_id", orderID)
	rec.Set("tenant_id", tenant.Id)
	rec.Set("tier_key", tier)
	rec.Set("period", period)
	rec.Set("bundle_id", bundle)
	rec.Set("gross_amount", amount)
	rec.Set("status", "pending")
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed checkout intent %q: %v", orderID, err)
	}
}

// TestMidtransSnap_PersistsIntentBeforeSnap pins the ordering the ruling
// requires: when the Snap API is called, the intent record for that
// order_id must already exist with the tier/period/bundle/amount/tenant
// the buyer is about to pay for — a crash between Snap and persistence
// must not leave a payable order the webhook cannot resolve.
func TestMidtransSnap_PersistsIntentBeforeSnap(t *testing.T) {
	resetRateLimiters()
	setMidtransEnv(t)
	t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year,75000:plus:month:restaurant_starter,750000:plus:year:restaurant_starter")
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "intentbuyer0001", "intent-api-key-1", "active")
	token := "intent-session-001"
	webOtpStore.createSession(hashWebToken(token), "intentbuyer0001")

	intentAtSnapTime := false
	orig := createMidtransSnap
	createMidtransSnap = func(charge midtransSnapCharge) (midtransSnapResult, error) {
		if rec, err := app.FindFirstRecordByData("midtrans_checkout_intents", "order_id", charge.OrderID); err == nil {
			intentAtSnapTime = rec.GetString("tier_key") == "plus" &&
				rec.GetString("period") == "year" &&
				rec.GetString("bundle_id") == "restaurant_starter" &&
				rec.GetString("gross_amount") == "750000" &&
				rec.GetString("tenant_id") == "intentbuyer0001" &&
				rec.GetString("status") == "pending"
		}
		return midtransSnapResult{Token: "snap-token-intent", RedirectURL: "https://app.midtrans.com/snap/intent"}, nil
	}
	defer func() { createMidtransSnap = orig }()

	rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil,
		`{"tier_key":"plus","period":"yearly","bundle":"restaurant_starter"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 from snap endpoint, got %d: %s", rec.Code, rec.Body.String())
	}
	if !intentAtSnapTime {
		t.Fatal("checkout intent must be persisted (tier/period/bundle/amount/tenant) BEFORE the Snap API call")
	}
	var resp struct {
		OrderID string `json:"order_id"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil || resp.OrderID == "" {
		t.Fatalf("snap response missing order_id: %v %s", err, rec.Body.String())
	}
}

// TestMidtransWebhook_NoIntentNoMint is the fail-safe: a settled charge
// whose order_id has no checkout intent (and no known subscription to
// renew) mints NO licence, even when its amount maps cleanly in
// MIDTRANS_PRICE_TIERS. Amount-as-identity is retired for minting; the
// 500 keeps Midtrans retrying so the operator sees the refusal.
func TestMidtransWebhook_NoIntentNoMint(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	body := midtransSignedBody("test-midtrans-server-key", "txn_mt_nointent", "OZ-PLUS-1755-NOINTENT",
		"sub_mt_nointent", "settlement", "200", "1490000", "plus", "nointent@example.com")
	rec := serveMidtrans(t, se, body)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 refusing a no-intent mint, got %d: %s", rec.Code, rec.Body.String())
	}
	if _, err := app.FindFirstRecordByData("license_keys", "midtrans_order_id", "OZ-PLUS-1755-NOINTENT"); err == nil {
		t.Fatal("expected NO license key minted without a checkout intent")
	}
	if _, err := app.FindFirstRecordByData("subscriptions", "midtrans_order_id", "OZ-PLUS-1755-NOINTENT"); err == nil {
		t.Fatal("expected NO subscription persisted without a checkout intent")
	}
}

// TestMidtransWebhook_IntentAuthoritativeOverAmountMap: the intent says
// pro/year for a discounted 100000 that appears in NO price-map entry.
// The webhook must mint pro — the intent is the identity, the amount is
// only verified exact against the intent. This is the whole point of
// G4#2 (promotions/discounts must not need amount-map entries).
func TestMidtransWebhook_IntentAuthoritativeOverAmountMap(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t) // map has no 100000 entry at all
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	seedMidtransCheckoutIntent(t, app, "OZ-PRO-1755-DISCOUNT", "pro", "year", "", "100000", "discount@example.com")
	body := midtransSignedBody("test-midtrans-server-key", "txn_mt_discount", "OZ-PRO-1755-DISCOUNT",
		"", "settlement", "200", "100000.00", "pro", "discount@example.com")
	rec := serveMidtrans(t, se, body)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 minting from intent at unmapped amount, got %d: %s", rec.Code, rec.Body.String())
	}
	keyRec, err := app.FindFirstRecordByData("license_keys", "midtrans_order_id", "OZ-PRO-1755-DISCOUNT")
	if err != nil {
		t.Fatalf("discount-intent license key not minted: %v", err)
	}
	if keyRec.GetString("tier_key") != "pro" {
		t.Errorf("expected pro tier from intent, got %q", keyRec.GetString("tier_key"))
	}
	// The intent is consumed by the settlement that used it.
	intent, err := app.FindFirstRecordByData("midtrans_checkout_intents", "order_id", "OZ-PRO-1755-DISCOUNT")
	if err != nil {
		t.Fatalf("intent record vanished: %v", err)
	}
	if intent.GetString("status") != "settled" || intent.GetString("transaction_id") != "txn_mt_discount" {
		t.Errorf("intent should be settled by txn_mt_discount, got status=%q txn=%q",
			intent.GetString("status"), intent.GetString("transaction_id"))
	}
	// Revenue capture resolves the tier from the intent too, not the map.
	rev, err := app.FindFirstRecordByData("revenue_events", "event_id", "txn_mt_discount")
	if err != nil {
		t.Fatalf("revenue event not captured: %v", err)
	}
	if rev.GetString("tier_key") != "pro" {
		t.Errorf("revenue tier should come from intent (pro), got %q", rev.GetString("tier_key"))
	}
}

// TestMidtransWebhook_IntentAmountMismatchRejects: the settled amount
// must equal the intent amount exactly. Paying a different (even
// price-mapped) amount for the order mints nothing.
func TestMidtransWebhook_IntentAmountMismatchRejects(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	seedMidtransCheckoutIntent(t, app, "OZ-PRO-1755-MISMATCH", "pro", "year", "", "100000", "mismatch@example.com")
	// 499000 maps to pro:year in the synthetic map — the OLD amount-map
	// logic would happily mint pro here. The intent said 100000.
	body := midtransSignedBody("test-midtrans-server-key", "txn_mt_mismatch", "OZ-PRO-1755-MISMATCH",
		"", "settlement", "200", "499000", "pro", "mismatch@example.com")
	rec := serveMidtrans(t, se, body)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("expected 500 on intent amount mismatch, got %d: %s", rec.Code, rec.Body.String())
	}
	if _, err := app.FindFirstRecordByData("license_keys", "midtrans_order_id", "OZ-PRO-1755-MISMATCH"); err == nil {
		t.Fatal("expected NO license key minted on intent amount mismatch")
	}
}

// TestMidtransWebhook_IntentCustomFieldDisagreement: custom fields are
// echoes, never authority — when any of tier/period/bundle/email
// disagrees with the intent, the charge is refused (tamper or a
// mis-wired checkout), even though the amount matches the intent.
func TestMidtransWebhook_IntentCustomFieldDisagreement(t *testing.T) {
	cases := []struct {
		name string
		body func(orderID string) string
	}{
		{"tier", func(orderID string) string {
			return midtransSignedBody("test-midtrans-server-key", "txn_cf_tier", orderID,
				"", "settlement", "200", "1490000", "premium", "cf@example.com")
		}},
		{"period", func(orderID string) string {
			return midtransSignedBodyPeriod("test-midtrans-server-key", "txn_cf_period", orderID,
				"", "settlement", "200", "1490000", "plus", "cf@example.com", "month")
		}},
		{"bundle", func(orderID string) string {
			return midtransSignedBodyBundle("test-midtrans-server-key", "txn_cf_bundle", orderID,
				"", "settlement", "200", "1490000", "plus", "cf@example.com", "restaurant_starter")
		}},
		{"email", func(orderID string) string {
			return midtransSignedBody("test-midtrans-server-key", "txn_cf_email", orderID,
				"", "settlement", "200", "1490000", "plus", "someone-else@example.com")
		}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			resetMidtransDedup()
			resetRateLimiters()
			setMidtransEnv(t)
			app, se := setupDirectApp(t)
			defer app.Cleanup()
			restore := stubReceiptEmail(t, new(string))
			defer restore()

			orderID := "OZ-PLUS-1755-CF-" + strings.ToUpper(tc.name)
			seedMidtransCheckoutIntent(t, app, orderID, "plus", "year", "", "1490000", "cf@example.com")
			rec := serveMidtrans(t, se, tc.body(orderID))
			if rec.Code != http.StatusInternalServerError {
				t.Fatalf("expected 500 on custom-field %s disagreement, got %d: %s", tc.name, rec.Code, rec.Body.String())
			}
			if _, err := app.FindFirstRecordByData("license_keys", "midtrans_order_id", orderID); err == nil {
				t.Fatalf("expected NO license key minted on custom-field %s disagreement", tc.name)
			}
		})
	}
}

// TestMidtransWebhook_KnownSubscriptionRenewalWithoutIntent pins the one
// no-intent path that stays: a recurring charge on a KNOWN subscription
// (new order_id, never went through Snap checkout) refreshes the same
// key via the amount-map cross-check. Refusing it would break every
// renewal; minting a NEW licence without an intent is what fails safe.
func TestMidtransWebhook_KnownSubscriptionRenewalWithoutIntent(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	seedMidtransCheckoutIntent(t, app, "OZ-PLUS-1755-FIRST", "plus", "year", "", "1490000", "renewintent@example.com")
	rec1 := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", "txn_mt_ri01",
		"OZ-PLUS-1755-FIRST", "sub_mt_ri01", "settlement", "200", "1490000", "plus", "renewintent@example.com"))
	if rec1.Code != http.StatusOK {
		t.Fatalf("expected 200 on first charge, got %d: %s", rec1.Code, rec1.Body.String())
	}
	keyRec1, err := app.FindFirstRecordByData("license_keys", "midtrans_sub_id", "sub_mt_ri01")
	if err != nil {
		t.Fatalf("first charge key not minted: %v", err)
	}

	rec2 := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", "txn_mt_ri02",
		"OZ-PLUS-1756-RENEW", "sub_mt_ri01", "settlement", "200", "1490000", "plus", "renewintent@example.com"))
	if rec2.Code != http.StatusOK {
		t.Fatalf("expected 200 on no-intent renewal of known subscription, got %d: %s", rec2.Code, rec2.Body.String())
	}
	keys, err := app.FindRecordsByFilter("license_keys", "midtrans_sub_id = 'sub_mt_ri01'", "", 10, 0, nil)
	if err != nil || len(keys) != 1 {
		t.Fatalf("expected exactly one key after renewal, got %d (err %v)", len(keys), err)
	}
	if keys[0].GetString("key") != keyRec1.GetString("key") {
		t.Errorf("renewal must refresh the SAME key, got %q want %q", keys[0].GetString("key"), keyRec1.GetString("key"))
	}
}

// TestMidtransCheckoutIntents_CollectionShape: the collection is born
// superuser-only (LSE-5 — an anonymous write could forge an intent for
// any tier/amount) and order_id is unique (one intent per order; a
// second write for the same order must fail, not overwrite).
func TestMidtransCheckoutIntents_CollectionShape(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	assertSuperuserOnlyRules(t, app, "midtrans_checkout_intents")

	seedMidtransCheckoutIntent(t, app, "OZ-PLUS-1755-UNIQ", "plus", "year", "", "1490000", "uniq@example.com")
	tenant, err := app.FindFirstRecordByData("tenants", "email", "uniq@example.com")
	if err != nil {
		t.Fatalf("seeded tenant not found: %v", err)
	}
	coll, err := app.FindCollectionByNameOrId("midtrans_checkout_intents")
	if err != nil {
		t.Fatalf("collection missing: %v", err)
	}
	dup := core.NewRecord(coll)
	dup.Set("order_id", "OZ-PLUS-1755-UNIQ")
	dup.Set("tenant_id", tenant.Id)
	dup.Set("tier_key", "premium")
	dup.Set("period", "year")
	dup.Set("gross_amount", "1")
	dup.Set("status", "pending")
	if err := app.Save(dup); err == nil {
		t.Fatal("duplicate order_id intent must fail the unique index, not overwrite")
	}
}
