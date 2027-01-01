package main

import (
	"encoding/json"
	"testing"
)

func paddleTxnData(t *testing.T, status, currency, email string, total int64) json.RawMessage {
	t.Helper()
	data, err := json.Marshal(map[string]any{
		"id": "txn_cur", "status": status, "currency_code": currency,
		"custom_data": map[string]string{"email": email},
		"totals":      map[string]int64{"grand_total": total},
	})
	if err != nil {
		t.Fatal(err)
	}
	return data
}

// Paddle totals are minor units of currency_code, not always USD cents:
// a EUR (or currency-less) transaction booked as USD corrupts revenue
// and consumes the event_id dedup key, so a corrected USD redelivery
// of the same event must still be able to book afterwards.
func TestPaddleCapture_NonUSDCurrencyRefused(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedDashboardTenant(t, app, "eur-rev@test.com")

	for _, tc := range []struct{ eventID, currency string }{
		{"evt_eur_001", "EUR"},
		{"evt_blank_cur_001", ""},
		{"evt_jpy_001", "JPY"},
	} {
		paddleCaptureRevenue(app, paddleEvent{EventID: tc.eventID, EventType: "transaction.completed",
			Data: paddleTxnData(t, "completed", tc.currency, "eur-rev@test.com", 999)})
	}
	if n := countRecords(t, app, "revenue_events"); n != 0 {
		t.Fatalf("revenue_events = %d, want 0 for non-USD/blank currency", n)
	}

	paddleCaptureRevenue(app, paddleEvent{EventID: "evt_eur_001", EventType: "transaction.completed",
		Data: paddleTxnData(t, "completed", "USD", "eur-rev@test.com", 999)})
	row, err := app.FindFirstRecordByData("revenue_events", "event_id", "evt_eur_001")
	if err != nil {
		t.Fatalf("USD redelivery did not book: %v", err)
	}
	if row.GetFloat("amount_usd") != 9.99 || row.GetString("currency") != "USD" {
		t.Errorf("row amount/currency = %v/%q, want 9.99/USD", row.GetFloat("amount_usd"), row.GetString("currency"))
	}

	paddleCaptureAdjustment(app, paddleEvent{EventID: "evt_eur_adj",
		Data: paddleTxnData(t, "refunded", "EUR", "eur-rev@test.com", 500)}, "refund")
	if n := countRecords(t, app, "revenue_adjustments"); n != 0 {
		t.Fatalf("revenue_adjustments = %d, want 0 for EUR adjustment", n)
	}
}

// Ledger guard: an unknown currency must refuse before booking a
// zero-amount row that consumes the dedup key.
func TestSaveRevenue_UnknownCurrencyRefused(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	tenantID, _ := seedDashboardTenant(t, app, "unknown-cur@test.com")

	if _, err := saveRevenueEvent(app, revenueEvent{
		Provider: "paddle", EventID: "evt_unknown_cur", TenantID: tenantID,
		NativeAmountMinor: 999, NativeCurrency: "EUR",
	}); err == nil {
		t.Fatal("saveRevenueEvent EUR: want error, got nil")
	}
	if _, err := saveRevenueAdjustment(app, revenueAdjustment{
		Provider: "paddle", EventID: "evt_unknown_cur_adj", TenantID: tenantID,
		Kind: "refund", NativeAmountMinor: 500, NativeCurrency: " EUR ",
	}); err == nil {
		t.Fatal("saveRevenueAdjustment EUR: want error, got nil")
	}
	if n := countRecords(t, app, "revenue_events"); n != 0 {
		t.Errorf("revenue_events = %d, want 0", n)
	}
	if n := countRecords(t, app, "revenue_adjustments"); n != 0 {
		t.Errorf("revenue_adjustments = %d, want 0", n)
	}
}
