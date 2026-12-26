package main

import (
	"encoding/base64"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// stubMidtransStatusAPI points MIDTRANS_API_URL at a fake status API that
// reports the given transaction_status (and refund_amount when non-empty)
// for whatever order_id is in the /v2/{order_id}/status path. It returns a
// pointer to the last Authorization header seen.
func stubMidtransStatusAPI(t *testing.T, status, refundAmount string) *string {
	t.Helper()
	var lastAuth string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		lastAuth = r.Header.Get("Authorization")
		orderID := strings.TrimSuffix(strings.TrimPrefix(r.URL.Path, "/v2/"), "/status")
		refund := ""
		if refundAmount != "" {
			refund = fmt.Sprintf(`,"refund_amount":%q`, refundAmount)
		}
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprintf(w, `{"status_code":"200","transaction_status":%q,"order_id":%q,"gross_amount":"149000.00"%s}`,
			status, orderID, refund)
	}))
	t.Cleanup(srv.Close)
	t.Setenv("MIDTRANS_API_URL", srv.URL)
	return &lastAuth
}

// and returns the app + serve closure used by the refund tests.
func TestMidtransWebhook_MutatedRefundNotConfirmedByStatusAPI(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	email := "mutated-refund@test.com"
	txnID := "txn-mutated-001"
	orderID := "OZ-MUTATED-001"
	seedMidtransCheckoutIntent(t, app, orderID, "plus", "month", "", "149000", email)
	serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_mutated_001", "settlement", "200", "149000", "plus", email))

	// Attack: replay the captured settlement notification with
	// transaction_status mutated to refund. The signature still verifies
	// (status is unsigned), but the status API says settlement.
	stubMidtransStatusAPI(t, "settlement", "")
	rec := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_mutated_001", "refund", "200", "149000", "plus", email))
	if rec.Code == http.StatusOK {
		t.Fatalf("unconfirmed refund: expected non-200 (fail closed), got 200")
	}
	sub, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", "sub_mutated_001")
	if err != nil {
		t.Fatalf("subscription lookup: %v", err)
	}
	if sub.GetString("status") != "active" {
		t.Errorf("sub status = %q, want active (no mutation on unconfirmed refund)", sub.GetString("status"))
	}
	if n := countRecords(t, app, "revenue_adjustments"); n != 0 {
		t.Errorf("revenue_adjustments = %d, want 0", n)
	}
}

func TestMidtransWebhook_RefundStatusAPIErrorFailsClosed(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	email := "api-error-refund@test.com"
	txnID := "txn-apierr-001"
	orderID := "OZ-APIERR-001"
	seedMidtransCheckoutIntent(t, app, orderID, "plus", "month", "", "149000", email)
	serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_apierr_001", "settlement", "200", "149000", "plus", email))

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "upstream down", http.StatusBadGateway)
	}))
	defer srv.Close()
	t.Setenv("MIDTRANS_API_URL", srv.URL)

	rec := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_apierr_001", "refund", "200", "149000", "plus", email))
	if rec.Code == http.StatusOK {
		t.Fatalf("refund with status API down: expected non-200 (retry), got 200")
	}
	sub, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", "sub_apierr_001")
	if err != nil {
		t.Fatalf("subscription lookup: %v", err)
	}
	if sub.GetString("status") != "active" {
		t.Errorf("sub status = %q, want active", sub.GetString("status"))
	}
	if n := countRecords(t, app, "revenue_adjustments"); n != 0 {
		t.Errorf("revenue_adjustments = %d, want 0", n)
	}
}

func TestMidtransWebhook_ConfirmedRefundMutates(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	email := "confirmed-refund@test.com"
	txnID := "txn-confirmed-001"
	orderID := "OZ-CONFIRMED-001"
	seedMidtransCheckoutIntent(t, app, orderID, "plus", "month", "", "149000", email)
	serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_confirmed_001", "settlement", "200", "149000", "plus", email))

	auth := stubMidtransStatusAPI(t, "refund", "")
	rec := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_confirmed_001", "refund", "200", "149000", "plus", email))
	if rec.Code != http.StatusOK {
		t.Fatalf("confirmed refund: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	wantAuth := "Basic " + base64.StdEncoding.EncodeToString([]byte("test-midtrans-server-key:"))
	if *auth != wantAuth {
		t.Errorf("status API auth = %q, want Basic server-key", *auth)
	}
	sub, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", "sub_confirmed_001")
	if err != nil {
		t.Fatalf("subscription lookup: %v", err)
	}
	if sub.GetString("status") != "grace_period" {
		t.Errorf("sub status = %q, want grace_period", sub.GetString("status"))
	}
	if _, err := app.FindFirstRecordByData("revenue_adjustments", "event_id", midtransAdjustmentEventID("refund", txnID)); err != nil {
		t.Errorf("expected refund adjustment: %v", err)
	}
}

func TestMidtransWebhook_PartialRefundAmountMismatchFailsClosed(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	email := "partial-mismatch@test.com"
	txnID := "txn-partial-mismatch-001"
	orderID := "OZ-PARTIAL-MISMATCH-001"
	seedMidtransCheckoutIntent(t, app, orderID, "plus", "month", "", "149000", email)
	serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_partial_mismatch_001", "settlement", "200", "149000", "plus", email))

	// Notification claims 50000 refunded; status API says 10000. The
	// refund_amount field is unsigned, so the API figure governs and a
	// mismatch must not mutate.
	stubMidtransStatusAPI(t, "partial_refund", "10000.00")
	raw := fmt.Sprintf(`{
	  "transaction_id": %q,"order_id": %q,"transaction_status": "partial_refund","status_code": "200",
	  "gross_amount": "149000","refund_amount": "50000","fraud_status": "accept","payment_type": "qris",
	  "signature_key": "SIGNATURE","settlement_time": "2026-08-18 10:00:00"
	}`, txnID, orderID)
	sig := signMidtrans("test-midtrans-server-key", orderID, "200", "149000")
	body := strings.Replace(raw, `"signature_key": "SIGNATURE"`, fmt.Sprintf(`"signature_key": %q`, sig), 1)
	rec := serveMidtrans(t, se, body)
	if rec.Code == http.StatusOK {
		t.Fatalf("amount-mismatched partial refund: expected non-200, got 200")
	}
	if n := countRecords(t, app, "revenue_adjustments"); n != 0 {
		t.Errorf("revenue_adjustments = %d, want 0", n)
	}
}

func TestMidtransWebhook_ConfirmedChargebackMutates(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	email := "chargeback@test.com"
	txnID := "txn-chargeback-001"
	orderID := "OZ-CHARGEBACK-001"
	seedMidtransCheckoutIntent(t, app, orderID, "plus", "month", "", "149000", email)
	serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_chargeback_001", "settlement", "200", "149000", "plus", email))

	stubMidtransStatusAPI(t, "chargeback", "")
	rec := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", txnID, orderID, "sub_chargeback_001", "chargeback", "200", "149000", "plus", email))
	if rec.Code != http.StatusOK {
		t.Fatalf("confirmed chargeback: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	sub, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", "sub_chargeback_001")
	if err != nil {
		t.Fatalf("subscription lookup: %v", err)
	}
	if sub.GetString("status") != "grace_period" {
		t.Errorf("sub status = %q, want grace_period", sub.GetString("status"))
	}
	adj, err := app.FindFirstRecordByData("revenue_adjustments", "event_id", midtransAdjustmentEventID("chargeback", txnID))
	if err != nil {
		t.Fatalf("expected chargeback adjustment: %v", err)
	}
	if adj.GetString("kind") != "chargeback" {
		t.Errorf("kind = %q, want chargeback", adj.GetString("kind"))
	}
}
