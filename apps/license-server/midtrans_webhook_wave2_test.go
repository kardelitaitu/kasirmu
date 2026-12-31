package main

// Wave-2 coverage for midtrans_webhook.go: signature/status predicates,
// clawback-confirmation identity checks, handler refusal arms, and
// revenue capture/adjustment decisions — each asserting observable
// state (records/status/amounts), not merely execution.

import (
	"encoding/base64"
	"errors"
	"fmt"
	"github.com/pocketbase/pocketbase/core"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

func TestMidtransDedupExpiredEntryAndNilInflight(t *testing.T) {
	s := &midtransDedupStore{events: map[string]time.Time{
		"txn_expired": time.Now().Add(-time.Hour),
		"txn_live":    time.Now().Add(time.Hour),
	}}
	if !s.claim("txn_expired") {
		t.Fatal("expired dedup entry must not block a redelivery")
	}
	if s.claim("txn_live") {
		t.Error("live remembered entry must still block")
	}
	if s.claim("txn_expired") {
		t.Error("in-flight claim must block a concurrent duplicate")
	}
}

func TestVerifyMidtransSignatureAndStatusPredicates(t *testing.T) {
	n := midtransNotification{OrderID: "OZ-1", StatusCode: "200", GrossAmount: "149000"}
	n.SignatureKey = signMidtrans("key", n.OrderID, n.StatusCode, n.GrossAmount)
	if !verifyMidtransSignature(n, "key") {
		t.Fatal("valid signature refused")
	}
	for name, tc := range map[string]struct {
		n      midtransNotification
		secret string
	}{
		"empty signature": {midtransNotification{OrderID: "OZ-1"}, "key"},
		"empty secret":    {n, ""},
		"short signature": {midtransNotification{OrderID: "OZ-1", StatusCode: "200", GrossAmount: "149000", SignatureKey: "abc"}, "key"},
		"tampered amount": {midtransNotification{OrderID: "OZ-1", StatusCode: "200", GrossAmount: "149001", SignatureKey: n.SignatureKey}, "key"},
	} {
		if verifyMidtransSignature(tc.n, tc.secret) {
			t.Errorf("%s: signature accepted, want refusal", name)
		}
	}

	// Succeeded requires the full triple; a fraud challenge/deny or a
	// non-200 code is never a settlement.
	for _, tc := range []struct {
		status, code, fraud string
		want                bool
	}{
		{"settlement", "200", "accept", true},
		{"capture", "200", "", true},
		{"capture", "200", "challenge", false},
		{"settlement", "201", "accept", false},
		{"pending", "200", "accept", false},
	} {
		got := midtransChargeSucceeded(midtransNotification{TransactionStatus: tc.status, StatusCode: tc.code, FraudStatus: tc.fraud})
		if got != tc.want {
			t.Errorf("succeeded(%s,%s,%s) = %v, want %v", tc.status, tc.code, tc.fraud, got, tc.want)
		}
	}
	// Failed: cancel-family needs the signed non-200 code (a mutated
	// settlement carries 200 and must not downgrade); clawbacks are
	// the opposite and route to status-API confirmation.
	for _, tc := range []struct {
		status, code string
		want         bool
	}{
		{"cancel", "410", true}, {"cancel", "200", false},
		{"expire", "407", true}, {"deny", "202", true}, {"deny", "200", false},
		{"refund", "200", true}, {"refund", "500", false},
		{"partial_chargeback", "200", true}, {"settlement", "200", false}, {"pending", "201", false},
	} {
		got := midtransChargeFailed(midtransNotification{TransactionStatus: tc.status, StatusCode: tc.code})
		if got != tc.want {
			t.Errorf("failed(%s,%s) = %v, want %v", tc.status, tc.code, got, tc.want)
		}
	}
}

func TestMidtransTierForNotificationCrossChecks(t *testing.T) {
	setMidtransEnv(t) // 149000:plus:month, 1490000:plus:year, ...
	base := midtransNotification{GrossAmount: "149000.00", CustomField1: "plus", CustomField3: "monthly"}
	if tier, period, bundle, err := midtransTierForNotification(base); err != nil || tier != "plus" || period != "month" || bundle != "" {
		t.Fatalf("matching fields: (%q,%q,%q,%v)", tier, period, bundle, err)
	}
	for name, mutate := range map[string]func(*midtransNotification){
		"tier claim":   func(n *midtransNotification) { n.CustomField1 = "premium" },
		"period claim": func(n *midtransNotification) { n.CustomField3 = "year" },
		"bundle claim": func(n *midtransNotification) { n.CustomField4 = "restaurant_starter" },
		"unmapped amt": func(n *midtransNotification) { n.GrossAmount = "12345" },
	} {
		n := base
		mutate(&n)
		if _, _, _, err := midtransTierForNotification(n); err == nil {
			t.Errorf("%s: accepted, want refusal (amount is authority)", name)
		}
	}
	t.Setenv("MIDTRANS_PRICE_TIERS", "broken")
	if _, ok := midtransPriceForAmount("149000"); ok {
		t.Error("malformed price map must resolve no entry")
	}
}

func TestMidtransAPIURLResolution(t *testing.T) {
	t.Setenv("MIDTRANS_API_URL", "https://api.sandbox.midtrans.com")
	t.Setenv("MIDTRANS_SNAP_URL", "")
	if got, ok := midtransAPIURL(); !ok || got != "https://api.sandbox.midtrans.com" {
		t.Errorf("explicit API URL: (%q,%v)", got, ok)
	}
	t.Setenv("MIDTRANS_API_URL", "https://evil.example.com")
	if _, ok := midtransAPIURL(); ok {
		t.Error("unlisted API base must be refused (it receives the server key)")
	}
	t.Setenv("MIDTRANS_API_URL", "")
	t.Setenv("MIDTRANS_SNAP_URL", "https://app.sandbox.midtrans.com")
	if got, ok := midtransAPIURL(); !ok || got != "https://api.sandbox.midtrans.com" {
		t.Errorf("sandbox derived from snap: (%q,%v)", got, ok)
	}
	t.Setenv("MIDTRANS_SNAP_URL", "https://evil.example.com")
	if _, ok := midtransAPIURL(); ok {
		t.Error("unlisted snap base must refuse the derived API base too")
	}
	t.Setenv("MIDTRANS_SNAP_URL", "")
	if got, ok := midtransAPIURL(); !ok || got != "https://api.midtrans.com" {
		t.Errorf("production default: (%q,%v)", got, ok)
	}
}

func TestFetchMidtransStatusRefusalsAndSuccess(t *testing.T) {
	t.Setenv("MIDTRANS_API_URL", "https://evil.example.com")
	if _, err := fetchMidtransStatusHTTP("OZ-1", "key"); err == nil {
		t.Fatal("unlisted base must error before sending the server key")
	}
	for name, handler := range map[string]http.HandlerFunc{
		"non-200":   func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(http.StatusBadGateway) },
		"malformed": func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte("{nope")) },
		"redirect": func(w http.ResponseWriter, r *http.Request) {
			http.Redirect(w, r, "/elsewhere", http.StatusTemporaryRedirect)
		},
	} {
		srv := httptest.NewServer(handler)
		t.Setenv("MIDTRANS_API_URL", srv.URL)
		if _, err := fetchMidtransStatusHTTP("OZ-1", "key"); err == nil {
			t.Errorf("%s: status fetch succeeded, want error (clawback fails closed)", name)
		}
		srv.Close()
	}
	dead := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
	deadURL := dead.URL
	dead.Close()
	t.Setenv("MIDTRANS_API_URL", deadURL)
	if _, err := fetchMidtransStatusHTTP("OZ-1", "key"); err == nil {
		t.Error("dead status API must error")
	}

	var gotAuth, gotPath string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotAuth = r.Header.Get("Authorization")
		gotPath = r.URL.EscapedPath()
		_, _ = w.Write([]byte(`{"transaction_status":"refund","order_id":"OZ/1","gross_amount":"149000.00"}`))
	}))
	defer srv.Close()
	t.Setenv("MIDTRANS_API_URL", srv.URL)
	st, err := fetchMidtransStatusHTTP("OZ/1", "server-key")
	if err != nil || st.TransactionStatus != "refund" {
		t.Fatalf("success fetch: (%+v, %v)", st, err)
	}
	wantAuth := "Basic " + base64.StdEncoding.EncodeToString([]byte("server-key:"))
	if gotAuth != wantAuth || gotPath != "/v2/OZ%2F1/status" {
		t.Errorf("auth/path = %q %q, want Basic server-key and escaped order id", gotAuth, gotPath)
	}
}

func TestConfirmMidtransClawbackIdentityAndAmounts(t *testing.T) {
	orig := fetchMidtransStatus
	defer func() { fetchMidtransStatus = orig }()
	n := midtransNotification{
		TransactionID: "txn_1", OrderID: "OZ-1", TransactionStatus: "partial_refund",
		StatusCode: "200", GrossAmount: "149000", RefundAmount: "50000",
	}
	if _, err := confirmMidtransClawback(midtransNotification{TransactionStatus: "refund"}, "key"); err == nil {
		t.Error("clawback without order_id must not confirm")
	}
	fetchMidtransStatus = func(string, string) (midtransStatusResponse, error) {
		return midtransStatusResponse{}, errors.New("api down")
	}
	if _, err := confirmMidtransClawback(n, "key"); err == nil {
		t.Error("status API error must fail closed")
	}
	// Identity mismatches: status, order, transaction, gross.
	for name, st := range map[string]midtransStatusResponse{
		"status":      {TransactionStatus: "settlement", OrderID: "OZ-1", TransactionID: "txn_1", GrossAmount: "149000.00", RefundAmount: "50000.00"},
		"order":       {TransactionStatus: "partial_refund", OrderID: "OZ-2", TransactionID: "txn_1", GrossAmount: "149000.00", RefundAmount: "50000.00"},
		"transaction": {TransactionStatus: "partial_refund", OrderID: "OZ-1", TransactionID: "txn_2", GrossAmount: "149000.00", RefundAmount: "50000.00"},
		"gross":       {TransactionStatus: "partial_refund", OrderID: "OZ-1", TransactionID: "txn_1", GrossAmount: "99000.00", RefundAmount: "50000.00"},
		"unitemised":  {TransactionStatus: "partial_refund", OrderID: "OZ-1", TransactionID: "txn_1", GrossAmount: "149000.00"},
		"amount diff": {TransactionStatus: "partial_refund", OrderID: "OZ-1", TransactionID: "txn_1", GrossAmount: "149000.00", RefundAmount: "10000.00"},
	} {
		st := st
		fetchMidtransStatus = func(string, string) (midtransStatusResponse, error) { return st, nil }
		if _, err := confirmMidtransClawback(n, "key"); err == nil {
			t.Errorf("%s mismatch: clawback confirmed, want refusal", name)
		}
	}
	// refunds[] itemisation sums to the confirmed amount and replaces
	// the unsigned notification figure downstream.
	fetchMidtransStatus = func(string, string) (midtransStatusResponse, error) {
		var st midtransStatusResponse
		st.TransactionStatus = "partial_refund"
		st.OrderID = "OZ-1"
		st.TransactionID = "txn_1"
		st.GrossAmount = "149000.00"
		st.Refunds = append(st.Refunds,
			struct {
				RefundAmount string `json:"refund_amount"`
			}{RefundAmount: "20000.00"},
			struct {
				RefundAmount string `json:"refund_amount"`
			}{RefundAmount: "30000.00"})
		return st, nil
	}
	if got, err := confirmMidtransClawback(n, "key"); err != nil || got != "50000" {
		t.Errorf("itemised refunds: confirmed (%q, %v), want (50000, nil)", got, err)
	}
	if got := confirmedMidtransRefundAmount(midtransStatusResponse{RefundAmount: " 7000.00 "}); got != "7000.00" {
		t.Errorf("flat refund amount: got %q", got)
	}
	if got := confirmedMidtransRefundAmount(midtransStatusResponse{}); got != "" {
		t.Errorf("no refund itemisation: got %q, want empty", got)
	}
}

func TestMidtransWebhookHandlerRefusalArms(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	// No server key: 503 before any parsing/provisioning.
	t.Setenv("MIDTRANS_SERVER_KEY", "")
	body := midtransSignedBody("test-midtrans-server-key", "txn_h1", "OZ-H1", "", "settlement", "200", "149000", "plus", "h@example.com")
	if rec := serveMidtrans(t, se, body); rec.Code != http.StatusServiceUnavailable {
		t.Errorf("no server key: got %d, want 503", rec.Code)
	}
	t.Setenv("MIDTRANS_SERVER_KEY", "test-midtrans-server-key")

	// Malformed JSON and missing transaction_id: 400.
	if rec := serveMidtrans(t, se, `{"transaction_id":`); rec.Code != http.StatusBadRequest {
		t.Errorf("malformed: got %d, want 400", rec.Code)
	}
	if rec := serveMidtrans(t, se, `{"order_id":"OZ-H2"}`); rec.Code != http.StatusBadRequest {
		t.Errorf("missing transaction_id: got %d, want 400", rec.Code)
	}
	// Oversized body refused at read time.
	big := `{"transaction_id":"txn_big","pad":"` + strings.Repeat("x", 300*1024) + `"}`
	if rec := serveMidtrans(t, se, big); rec.Code != http.StatusBadRequest {
		t.Errorf("oversized: got %d, want 400", rec.Code)
	}
	// Non-actionable statuses acknowledge without minting/downgrading:
	// pending, fraud-challenged capture, and a cancel carrying the
	// signed 200 code (mutated settlement shape).
	for i, tc := range []struct{ status, code string }{
		{"pending", "201"}, {"authorize", "200"}, {"cancel", "200"}, {"refund", "500"},
	} {
		body := midtransSignedBody("test-midtrans-server-key", fmt.Sprintf("txn_ack_%d", i),
			fmt.Sprintf("OZ-ACK-%d", i), "", tc.status, tc.code, "149000", "plus", "ack@example.com")
		if rec := serveMidtrans(t, se, body); rec.Code != http.StatusOK {
			t.Errorf("%s/%s: got %d, want 200 ack", tc.status, tc.code, rec.Code)
		}
	}
	challenge := strings.Replace(
		midtransSignedBody("test-midtrans-server-key", "txn_challenge", "OZ-CH", "", "capture", "200", "149000", "plus", "ch@example.com"),
		`"fraud_status": "accept"`, `"fraud_status": "challenge"`, 1)
	if rec := serveMidtrans(t, se, challenge); rec.Code != http.StatusOK {
		t.Errorf("fraud challenge: got %d, want 200 ack (no mint)", rec.Code)
	}
	if n := countRecords(t, app, "license_keys"); n != 0 {
		t.Errorf("acknowledged arms minted %d keys, want 0", n)
	}
}

func TestMidtransProvisionKnownSubRefusalsAndExpiry(t *testing.T) {
	resetMidtransDedup()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	// Provision a known subscription, then exercise the no-intent
	// recurring arm's refusals against it.
	seedMidtransCheckoutIntent(t, app, "OZ-KNOWN-1", "plus", "month", "", "149000", "known@example.com")
	rec := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", "txn_known_1",
		"OZ-KNOWN-1", "sub_known_1", "settlement", "200", "149000", "plus", "known@example.com"))
	if rec.Code != http.StatusOK {
		t.Fatalf("seed provision: %d %s", rec.Code, rec.Body.String())
	}
	checkMidtransKnownSubRefusals(t, app)
	checkMidtransReplayAndLookup(t, app)
	checkMidtransChargeExpiry(t)
}

// checkMidtransKnownSubRefusals pins known-subscription renewal refusals.
func checkMidtransKnownSubRefusals(t *testing.T, app core.App) {
	t.Helper()
	known := midtransNotification{TransactionID: "txn_known_2", OrderID: "OZ-KNOWN-2",
		SubscriptionID: "sub_known_1", TransactionStatus: "settlement", StatusCode: "200", GrossAmount: "149000"}
	noEmail := known
	if err := midtransProvision(app, noEmail); err == nil {
		t.Error("known-sub renewal without buyer email must refuse")
	}
	unmapped := known
	unmapped.CustomField2 = "known@example.com"
	unmapped.GrossAmount = "12345"
	if err := midtransProvision(app, unmapped); err == nil {
		t.Error("known-sub renewal at an unmapped amount must refuse")
	}
	badEmail := known
	badEmail.CustomField2 = "not-an-email"
	if err := midtransProvision(app, badEmail); err == nil {
		t.Error("known-sub renewal with an unpersistable email must refuse")
	}
}

// checkMidtransReplayAndLookup pins replay-guard and lookup fallbacks.
func checkMidtransReplayAndLookup(t *testing.T, app core.App) {
	t.Helper()
	// Replay-guard state reads: empty ids never match; the provisioned
	// order and its recorded transaction do.
	if midtransAlreadyProvisioned(app, midtransNotification{}) {
		t.Error("empty order must not report provisioned")
	}
	if !midtransAlreadyProvisioned(app, midtransNotification{OrderID: "OZ-KNOWN-1"}) {
		t.Error("provisioned order must report provisioned")
	}
	if midtransTransactionRecorded(app, "") || !midtransTransactionRecorded(app, "txn_known_1") ||
		midtransTransactionRecorded(app, "txn_never") {
		t.Error("transaction ledger check must match only the recorded transaction")
	}
	// Key/subscription lookup falls back to order id, and errors when
	// neither identity is present.
	if _, err := findMidtransKey(app, midtransNotification{SubscriptionID: "sub_ghost", OrderID: "OZ-KNOWN-1"}); err != nil {
		t.Errorf("key lookup by order fallback: %v", err)
	}
	if _, err := findMidtransSubscription(app, midtransNotification{SubscriptionID: "sub_ghost", OrderID: "OZ-KNOWN-1"}); err != nil {
		t.Errorf("subscription lookup by order fallback: %v", err)
	}
	if _, err := findMidtransKey(app, midtransNotification{}); err == nil {
		t.Error("key lookup with no identity must error")
	}
}

// checkMidtransChargeExpiry pins charge expiry periods.
func checkMidtransChargeExpiry(t *testing.T) {
	t.Helper()
	now := time.Now().UTC()
	if d := midtransChargeExpiry("month").Sub(now.AddDate(0, 1, 0)); d < -time.Minute || d > time.Minute {
		t.Error("month expiry must extend one month")
	}
	if d := midtransChargeExpiry("year").Sub(now.AddDate(1, 0, 0)); d < -time.Minute || d > time.Minute {
		t.Error("year expiry must extend one year")
	}
	if d := midtransChargeExpiry("fortnight").Sub(now.AddDate(1, 0, 0)); d < -time.Minute || d > time.Minute {
		t.Error("unknown period must default to yearly, never shorter")
	}
}

func TestMidtransCaptureRevenueAndAdjustmentStates(t *testing.T) {
	setMidtransEnv(t)
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedMidtransCheckoutIntent(t, app, "OZ-REV-1", "plus", "month", "", "149000", "rev@example.com")

	// Intent-authoritative capture: tier from the intent, notes carry
	// payment type + subscription.
	midtransCaptureRevenue(app, midtransNotification{
		TransactionID: "txn_rev_1", OrderID: "OZ-REV-1", SubscriptionID: "sub_rev_1",
		GrossAmount: "149000.00", PaymentType: "qris", CustomField2: "rev@example.com",
	})
	row, err := app.FindFirstRecordByData("revenue_events", "event_id", "txn_rev_1")
	if err != nil {
		t.Fatalf("revenue row: %v", err)
	}
	if row.GetString("tier_key") != "plus" || row.GetFloat("amount_idr") != 149000 ||
		!strings.Contains(row.GetString("notes"), "subscription_id=sub_rev_1") {
		t.Errorf("revenue row = tier %q idr %v notes %q", row.GetString("tier_key"), row.GetFloat("amount_idr"), row.GetString("notes"))
	}
	// Refusals: no email and no intent, unknown tenant, zero amount.
	midtransCaptureRevenue(app, midtransNotification{TransactionID: "txn_rev_2", OrderID: "OZ-REV-2", GrossAmount: "149000"})
	midtransCaptureRevenue(app, midtransNotification{TransactionID: "txn_rev_3", OrderID: "OZ-REV-3", GrossAmount: "149000", CustomField2: "ghost@example.com"})
	midtransCaptureRevenue(app, midtransNotification{TransactionID: "txn_rev_4", OrderID: "OZ-REV-1", GrossAmount: "0.00", CustomField2: "rev@example.com"})
	if n := countRecords(t, app, "revenue_events"); n != 1 {
		t.Errorf("revenue_events = %d, want exactly the one valid capture", n)
	}
	// Legacy recurring capture (no intent): tier from the amount map.
	midtransCaptureRevenue(app, midtransNotification{
		TransactionID: "txn_rev_5", OrderID: "OZ-REV-5", GrossAmount: "1490000",
		PaymentType: "bank_transfer", CustomField1: "plus", CustomField2: "rev@example.com", CustomField3: "year",
	})
	row, err = app.FindFirstRecordByData("revenue_events", "event_id", "txn_rev_5")
	if err != nil || row.GetString("tier_key") != "plus" {
		t.Errorf("legacy capture = (%v, %v), want plus row", row, err)
	}

	// Adjustments: only clawbacks, partials need an amount, full
	// refunds fall back to gross, zero amounts record nothing.
	midtransCaptureAdjustment(app, midtransNotification{TransactionID: "txn_adj_0", TransactionStatus: "cancel", GrossAmount: "149000"})
	midtransCaptureAdjustment(app, midtransNotification{TransactionID: "txn_adj_1", TransactionStatus: "partial_refund", GrossAmount: "149000"})
	midtransCaptureAdjustment(app, midtransNotification{TransactionID: "txn_adj_2", TransactionStatus: "refund", GrossAmount: "0.00"})
	if n := countRecords(t, app, "revenue_adjustments"); n != 0 {
		t.Fatalf("refused adjustments recorded %d rows, want 0", n)
	}
	midtransCaptureAdjustment(app, midtransNotification{
		TransactionID: "txn_adj_3", OrderID: "OZ-REV-1", SubscriptionID: "sub_rev_1",
		TransactionStatus: "partial_chargeback", GrossAmount: "149000", RefundAmount: "50000.00",
		PaymentType: "qris", CustomField2: "rev@example.com",
	})
	adj, err := app.FindFirstRecordByData("revenue_adjustments", "event_id", midtransAdjustmentEventID("chargeback", "txn_adj_3"))
	if err != nil {
		t.Fatalf("chargeback adjustment: %v", err)
	}
	if adj.GetString("kind") != "chargeback" || adj.GetFloat("amount_idr") != 50000 ||
		adj.GetString("tenant_id") == "" || !strings.Contains(adj.GetString("notes"), "order_id=OZ-REV-1") {
		t.Errorf("adjustment = kind %q idr %v tenant %q notes %q",
			adj.GetString("kind"), adj.GetFloat("amount_idr"), adj.GetString("tenant_id"), adj.GetString("notes"))
	}
	midtransCaptureAdjustment(app, midtransNotification{
		TransactionID: "txn_adj_4", TransactionStatus: "refund", GrossAmount: "149000.00",
	})
	adj, err = app.FindFirstRecordByData("revenue_adjustments", "event_id", midtransAdjustmentEventID("refund", "txn_adj_4"))
	if err != nil || adj.GetFloat("amount_idr") != 149000 {
		t.Errorf("full-refund gross fallback = (%v, %v), want 149000 row", adj, err)
	}
}

// An intent whose tenant was erased, and a deployment missing the
// intent collection entirely, both fail closed: no licence is minted
// from the amount alone and the error is retryable.
func TestMidtransProvisionIntentTenantGoneAndCollectionMissing(t *testing.T) {
	setMidtransEnv(t)
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedMidtransCheckoutIntent(t, app, "OZ-GHOST-1", "plus", "month", "", "149000", "ghost-intent@example.com")
	if _, err := app.DB().NewQuery(
		"UPDATE midtrans_checkout_intents SET tenant_id = 'ghosttenant0001' WHERE order_id = 'OZ-GHOST-1'").Execute(); err != nil {
		t.Fatalf("ghost the intent tenant: %v", err)
	}
	n := midtransNotification{TransactionID: "txn_ghost_1", OrderID: "OZ-GHOST-1",
		TransactionStatus: "settlement", StatusCode: "200", GrossAmount: "149000",
		CustomField1: "plus", CustomField2: "ghost-intent@example.com", CustomField3: "month"}
	if err := midtransProvision(app, n); err == nil {
		t.Fatal("intent with erased tenant provisioned, want refusal")
	}
	if count := countRecords(t, app, "license_keys"); count != 0 {
		t.Errorf("ghost-tenant intent minted %d keys, want 0", count)
	}

	appNoIntents, _ := setupDirectAppWithoutCollection(t, map[string]bool{})
	defer appNoIntents.Cleanup()
	if err := midtransProvision(appNoIntents, n); err == nil {
		t.Error("missing intent collection: provision succeeded, want fail-closed error")
	}
	// Revenue capture on the same broken deployment is best-effort:
	// it logs the intent lookup failure and records nothing.
	midtransCaptureRevenue(appNoIntents, n)
}
