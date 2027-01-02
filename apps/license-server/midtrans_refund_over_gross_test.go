package main

import "testing"

// A clawback can never return more than the charge took. The confirmed
// refund amount was compared only against the notification's unsigned
// claim, never against gross_amount: a status API (or, for a full
// clawback the API does not itemise, the unsigned claim itself, which
// midtransCaptureAdjustment books verbatim) naming more than gross
// booked a revenue adjustment larger than the revenue, driving net
// negative and consuming the adjustment dedup key so a corrected
// redelivery could never repair the ledger. Amounts at or below gross
// keep confirming, including a full refund of exactly gross.
func TestConfirmMidtransClawbackRefusesRefundOverGross(t *testing.T) {
	orig := fetchMidtransStatus
	defer func() { fetchMidtransStatus = orig }()

	cases := []struct {
		name    string
		status  string
		claimed string
		st      midtransStatusResponse
		wantErr bool
	}{
		{
			name:    "api flat amount over gross",
			status:  "partial_refund",
			claimed: "200000",
			st: midtransStatusResponse{
				TransactionStatus: "partial_refund", OrderID: "OZ-1", TransactionID: "txn_1",
				GrossAmount: "149000.00", RefundAmount: "200000.00",
			},
			wantErr: true,
		},
		{
			name:    "unsigned claim over gross, api does not itemise full refund",
			status:  "refund",
			claimed: "999999",
			st: midtransStatusResponse{
				TransactionStatus: "refund", OrderID: "OZ-1", TransactionID: "txn_1",
				GrossAmount: "149000.00",
			},
			wantErr: true,
		},
		{
			name:    "api flat amount negative",
			status:  "refund",
			claimed: "",
			st: midtransStatusResponse{
				TransactionStatus: "refund", OrderID: "OZ-1", TransactionID: "txn_1",
				GrossAmount: "149000.00", RefundAmount: "-5000.00",
			},
			wantErr: true,
		},
		{
			name:    "claimed amount zero",
			status:  "refund",
			claimed: "0.00",
			st: midtransStatusResponse{
				TransactionStatus: "refund", OrderID: "OZ-1", TransactionID: "txn_1",
				GrossAmount: "149000.00",
			},
			wantErr: true,
		},
		{
			name:    "full refund of exactly gross",
			status:  "refund",
			claimed: "149000",
			st: midtransStatusResponse{
				TransactionStatus: "refund", OrderID: "OZ-1", TransactionID: "txn_1",
				GrossAmount: "149000.00", RefundAmount: "149000.00",
			},
			wantErr: false,
		},
		{
			name:    "partial refund below gross",
			status:  "partial_refund",
			claimed: "50000",
			st: midtransStatusResponse{
				TransactionStatus: "partial_refund", OrderID: "OZ-1", TransactionID: "txn_1",
				GrossAmount: "149000.00", RefundAmount: "50000.00",
			},
			wantErr: false,
		},
	}
	for _, c := range cases {
		st := c.st
		fetchMidtransStatus = func(string, string) (midtransStatusResponse, error) {
			return st, nil
		}
		n := midtransNotification{
			TransactionID: "txn_1", OrderID: "OZ-1", TransactionStatus: c.status,
			StatusCode: "200", GrossAmount: "149000", RefundAmount: c.claimed,
		}
		_, err := confirmMidtransClawback(n, "key")
		if c.wantErr && err == nil {
			t.Errorf("%s: clawback confirmed, want refusal", c.name)
		}
		if !c.wantErr && err != nil {
			t.Errorf("%s: clawback refused (%v), want confirmation", c.name, err)
		}
	}
}

// The refunds[] sum must not wrap int64 into a small positive total
// that then confirms and books as the clawback: three entries near
// 2^62 sum past int64 and wrap. An overflowing itemisation confirms
// nothing (""), so a partial clawback refuses as unitemised instead
// of booking the wrapped figure under the dedup key.
func TestConfirmedMidtransRefundAmountOverflowConfirmsNothing(t *testing.T) {
	var st midtransStatusResponse
	for i := 0; i < 3; i++ {
		st.Refunds = append(st.Refunds, struct {
			RefundAmount string `json:"refund_amount"`
		}{RefundAmount: "6148914691236517206"})
	}
	if got := confirmedMidtransRefundAmount(st); got != "" {
		t.Errorf("overflowing refunds[] sum = %q, want empty (confirm nothing)", got)
	}
}
