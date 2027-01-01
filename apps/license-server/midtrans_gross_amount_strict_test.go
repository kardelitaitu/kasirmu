package main

import "testing"

// Midtrans sends gross_amount / refund_amount as a plain decimal string
// ("199000" or "199000.00"). parseMidtransGrossAmountMinor must refuse
// every other shape instead of letting strconv.ParseFloat reinterpret
// it: a signed or scientific-notation amount books revenue the price
// map (normalizeMidtransAmount, digits-only) never matched, and a
// negative refunds[] entry offsets the API-confirmed clawback total
// in confirmedMidtransRefundAmount, understating the refund the
// webhook then validates and books as an adjustment. Refusal is 0,
// the existing sentinel every caller already treats as "do not book".
func TestParseMidtransGrossAmountMinorRefusesNonCanonical(t *testing.T) {
	refused := []string{
		"-149000.00",              // negative: must not offset a refund sum
		"+149000",                 // signed
		"1.49e5",                  // scientific notation ParseFloat accepts
		"Inf",                     // ParseFloat accepts; int64 conversion overflows
		"NaN",                     // ParseFloat accepts; int64 conversion overflows
		".50",                     // no whole-rupiah part; used to book 1
		"149000.",                 // dangling decimal point
		"149000.999",              // sub-sen precision Midtrans never sends
		"0x1p17",                  // hex float ParseFloat accepts
		"99999999999999999999.00", // beyond int64; float conversion overflowed
		"9223372036854775807.99",  // rounding would overflow int64
	}
	for _, in := range refused {
		if got := parseMidtransGrossAmountMinor(in); got != 0 {
			t.Errorf("parseMidtransGrossAmountMinor(%q) = %d, want 0 (refused)", in, got)
		}
	}

	// Canonical shapes keep their documented behaviour, including the
	// half-up rounding of the sen fraction. An amount above the
	// maxRevenueAmountMinor booking ceiling still parses: the booking
	// layer refuses it with the transaction id in the log
	// (TestRevenueCapture_OverBoundAmountRefusalIsLogged), which a
	// parse-level refusal would silence.
	accepted := []struct {
		input string
		want  int64
	}{
		{" 149000.00 ", 149000},
		{"0149000.00", 149000},
		{"149000.5", 149001},
		{"149000.49", 149000},
		{"1000000000001", 1000000000001},
	}
	for _, c := range accepted {
		if got := parseMidtransGrossAmountMinor(c.input); got != c.want {
			t.Errorf("parseMidtransGrossAmountMinor(%q) = %d, want %d", c.input, got, c.want)
		}
	}
}

// A negative refunds[] entry must not shrink the API-confirmed
// clawback: the confirmed total is the sum of the genuine refund
// entries only, so validateMidtransRefundAmount compares the
// notification claim against the real clawed-back amount.
func TestConfirmedMidtransRefundAmountIgnoresNegativeEntry(t *testing.T) {
	var st midtransStatusResponse
	st.Refunds = append(st.Refunds,
		struct {
			RefundAmount string `json:"refund_amount"`
		}{RefundAmount: "100000.00"},
		struct {
			RefundAmount string `json:"refund_amount"`
		}{RefundAmount: "-90000.00"})
	if got := confirmedMidtransRefundAmount(st); got != "100000" {
		t.Errorf("confirmedMidtransRefundAmount with negative entry = %q, want %q", got, "100000")
	}
}
