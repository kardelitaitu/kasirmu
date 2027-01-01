package main

// Wave-2 coverage for midtrans_checkout.go: Snap URL/amount refusals,
// the outbound Snap call's error arms, and the checkout handler's
// auth/origin/provider-failure states (including that a provider
// failure leaves the persisted intent pending, never a token).

import (
	"encoding/base64"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestMidtransSnapURLAndAmountRefusals(t *testing.T) {
	checkMidtransSnapURLRefusals(t)
	checkMidtransAmountRefusals(t)
	if got := midtransBundleItemSuffix("restaurant_starter"); got != " + Restaurant Starter" {
		t.Errorf("bundle suffix = %q", got)
	}
	if got := midtransBundleItemSuffix(""); got != "" {
		t.Errorf("plain suffix = %q, want empty", got)
	}
	if got := midtransBundleItemSuffix("fancy"); got != "" {
		t.Errorf("unknown bundle suffix = %q, want empty", got)
	}
	// Order ids are tier-prefixed and unique per call (they key
	// webhook provisioning and the intent record).
	a, b := midtransOrderID("plus"), midtransOrderID("plus")
	if !strings.HasPrefix(a, "OZ-PLUS-") || a == b {
		t.Errorf("order ids %q / %q must be OZ-PLUS- prefixed and distinct", a, b)
	}
}

// checkMidtransSnapURLRefusals pins the Snap base allowlist.
func checkMidtransSnapURLRefusals(t *testing.T) {
	t.Helper()
	t.Setenv("MIDTRANS_SNAP_URL", "")
	if got, ok := midtransSnapURL(); !ok || got != "https://app.midtrans.com" {
		t.Errorf("default snap URL: (%q,%v)", got, ok)
	}
	t.Setenv("MIDTRANS_SNAP_URL", "https://app.sandbox.midtrans.com")
	if got, ok := midtransSnapURL(); !ok || got != "https://app.sandbox.midtrans.com" {
		t.Errorf("sandbox snap URL: (%q,%v)", got, ok)
	}
	t.Setenv("MIDTRANS_SNAP_URL", "https://evil.example.com")
	if _, ok := midtransSnapURL(); ok {
		t.Error("unlisted snap base must be refused (it receives the server key + buyer email)")
	}
}

// checkMidtransAmountRefusals pins price-map parsing and refusals.
func checkMidtransAmountRefusals(t *testing.T) {
	t.Helper()
	t.Setenv("MIDTRANS_PRICE_TIERS", "broken")
	if _, ok := midtransAmountForTier("plus", "month", ""); ok {
		t.Error("malformed price map must price nothing")
	}
	t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,75000:plus:month:restaurant_starter")
	if amt, ok := midtransAmountForTier("plus", "monthly", " Restaurant_Starter "); !ok || amt != "75000" {
		t.Errorf("bundle amount: (%q,%v), want (75000,true)", amt, ok)
	}
	for _, tc := range [][3]string{
		{"enterprise", "month", ""}, // unpublished combination
		{"plus", "fortnight", ""},   // unknown period
		{"plus", "month", "fancy"},  // unknown bundle normalises away, then unmapped bundle price... plain price exists
	} {
		// The unknown-bundle case normalises to the plain bundle, so it
		// prices the plain amount; the others must refuse.
		amt, ok := midtransAmountForTier(tc[0], tc[1], tc[2])
		if tc[2] == "fancy" {
			if !ok || amt != "49000" {
				t.Errorf("unknown bundle should normalise to plain: (%q,%v)", amt, ok)
			}
			continue
		}
		if ok {
			t.Errorf("amountForTier%v = %q, want refusal", tc, amt)
		}
	}
}

func TestCreateMidtransSnapHTTPRefusalsAndSuccess(t *testing.T) {
	charge := midtransSnapCharge{
		OrderID: "OZ-PLUS-1-abcdef", GrossAmount: "75000", TierKey: "plus",
		Period: "month", Bundle: "restaurant_starter", Email: "buyer@example.com",
	}
	t.Setenv("MIDTRANS_SERVER_KEY", "")
	if _, err := createMidtransSnapHTTP(charge); err == nil {
		t.Fatal("missing server key must error before any call")
	}
	t.Setenv("MIDTRANS_SERVER_KEY", "test-server-key")
	t.Setenv("MIDTRANS_SNAP_URL", "https://evil.example.com")
	if _, err := createMidtransSnapHTTP(charge); err == nil {
		t.Fatal("unlisted snap base must error before sending the key")
	}
	for name, handler := range map[string]http.HandlerFunc{
		"provider 500": func(w http.ResponseWriter, r *http.Request) {
			w.WriteHeader(http.StatusInternalServerError)
			_, _ = w.Write([]byte("snap down"))
		},
		"malformed": func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte("{nope")) },
		"no token":  func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte(`{"redirect_url":"https://x"}`)) },
	} {
		srv := httptest.NewServer(handler)
		t.Setenv("MIDTRANS_SNAP_URL", srv.URL)
		if _, err := createMidtransSnapHTTP(charge); err == nil {
			t.Errorf("%s: snap creation succeeded, want error (no token handed to buyer)", name)
		}
		srv.Close()
	}
	dead := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
	deadURL := dead.URL
	dead.Close()
	t.Setenv("MIDTRANS_SNAP_URL", deadURL)
	if _, err := createMidtransSnapHTTP(charge); err == nil {
		t.Error("dead snap API must error")
	}

	// Success (201): Basic auth with the server key, and the payload
	// carries the fixed amount, bundle-labelled item and custom fields
	// the webhook cross-checks.
	var gotAuth string
	var payload map[string]any
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotAuth = r.Header.Get("Authorization")
		body, _ := io.ReadAll(r.Body)
		_ = json.Unmarshal(body, &payload)
		w.WriteHeader(http.StatusCreated)
		_, _ = w.Write([]byte(`{"token":"snap-tok","redirect_url":"https://app.midtrans.com/pay"}`))
	}))
	defer srv.Close()
	t.Setenv("MIDTRANS_SNAP_URL", srv.URL)
	result, err := createMidtransSnapHTTP(charge)
	if err != nil || result.Token != "snap-tok" || result.RedirectURL != "https://app.midtrans.com/pay" {
		t.Fatalf("snap success: (%+v, %v)", result, err)
	}
	wantAuth := "Basic " + base64.StdEncoding.EncodeToString([]byte("test-server-key:"))
	if gotAuth != wantAuth {
		t.Errorf("auth = %q, want Basic server-key", gotAuth)
	}
	if payload["custom_field1"] != "plus" || payload["custom_field2"] != "buyer@example.com" ||
		payload["custom_field3"] != "month" || payload["custom_field4"] != "restaurant_starter" {
		t.Errorf("custom fields = %v/%v/%v/%v", payload["custom_field1"], payload["custom_field2"], payload["custom_field3"], payload["custom_field4"])
	}
	items, _ := payload["item_details"].([]any)
	if len(items) != 1 {
		t.Fatalf("item_details = %v", payload["item_details"])
	}
	item, _ := items[0].(map[string]any)
	if name, _ := item["name"].(string); !strings.Contains(name, "Restaurant Starter") {
		t.Errorf("item name %q must label the bundle the buyer pays for", name)
	}
}

func TestMidtransSnapHandlerRefusalStates(t *testing.T) {
	resetRateLimiters()
	setMidtransEnv(t)
	t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year")
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "snapwave2000001", "snap-wave2-key", "active")
	token := "snap-wave2-session"
	webOtpStore.createSession(hashWebToken(token), "snapwave2000001")

	// Disallowed browser origin: 403 before auth/pricing.
	rec := servePost(t, se, midtransSnapPath, "Bearer "+token,
		map[string]string{"Origin": "https://evil.example.com"}, `{"tier_key":"plus","period":"month"}`)
	if rec.Code != http.StatusForbidden {
		t.Errorf("evil origin: got %d, want 403", rec.Code)
	}
	// Missing/malformed bearer: 401.
	if rec := servePost(t, se, midtransSnapPath, "", nil, `{"tier_key":"plus"}`); rec.Code != http.StatusUnauthorized {
		t.Errorf("no bearer: got %d, want 401", rec.Code)
	}
	// Session naming a tenant that no longer exists: 401, no intent.
	ghostToken := "snap-wave2-ghost"
	webOtpStore.createSession(hashWebToken(ghostToken), "ghosttenant0001")
	if rec := servePost(t, se, midtransSnapPath, "Bearer "+ghostToken, nil, `{"tier_key":"plus"}`); rec.Code != http.StatusUnauthorized {
		t.Errorf("ghost tenant session: got %d, want 401", rec.Code)
	}
	// Malformed JSON: 400.
	if rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil, `{"tier_key":`); rec.Code != http.StatusBadRequest {
		t.Errorf("malformed JSON: got %d, want 400", rec.Code)
	}
	if n := countRecords(t, app, "midtrans_checkout_intents"); n != 0 {
		t.Fatalf("refused checkouts persisted %d intents, want 0", n)
	}

	// Provider failure: 502, and the intent persisted before the Snap
	// call remains pending (the order was never payable; a signed
	// settlement for it would still resolve, a token was never issued).
	orig := createMidtransSnap
	createMidtransSnap = func(midtransSnapCharge) (midtransSnapResult, error) {
		return midtransSnapResult{}, errors.New("snap down")
	}
	defer func() { createMidtransSnap = orig }()
	rec = servePost(t, se, midtransSnapPath, "Bearer "+token, nil, `{"tier_key":"plus","period":"month"}`)
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("provider failure: got %d, want 502 (%s)", rec.Code, rec.Body.String())
	}
	intents, err := app.FindRecordsByFilter("midtrans_checkout_intents", "", "", 10, 0, nil)
	if err != nil || len(intents) != 1 {
		t.Fatalf("intents after provider failure = %d (err %v), want 1 pending", len(intents), err)
	}
	if intents[0].GetString("status") != "pending" || intents[0].GetString("gross_amount") != "49000" {
		t.Errorf("intent = status %q amount %q, want pending/49000",
			intents[0].GetString("status"), intents[0].GetString("gross_amount"))
	}

	// Period omitted defaults to yearly (the pricing page default):
	// the charge and its intent carry the yearly published amount.
	var gotCharge midtransSnapCharge
	createMidtransSnap = func(charge midtransSnapCharge) (midtransSnapResult, error) {
		gotCharge = charge
		return midtransSnapResult{Token: "snap-tok-year"}, nil
	}
	rec = servePost(t, se, midtransSnapPath, "Bearer "+token, nil, `{"tier_key":"plus"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("period-omitted checkout: got %d (%s)", rec.Code, rec.Body.String())
	}
	if gotCharge.Period != "year" || gotCharge.GrossAmount != "490000" {
		t.Errorf("default-period charge = period %q amount %q, want year/490000", gotCharge.Period, gotCharge.GrossAmount)
	}
}
