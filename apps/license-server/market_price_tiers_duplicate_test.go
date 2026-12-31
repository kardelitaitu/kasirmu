package main

// Duplicate tier entries in a PRICE_TIERS_<CURRENCY> map must refuse
// (skip + report, per the additive-optional contract) instead of
// silently resolving last-wins. The sibling provider maps already
// refuse duplicates (PADDLE_PRICE_TIERS duplicate price id,
// MIDTRANS_PRICE_TIERS duplicate gross_amount: "one amount maps to
// exactly one tier"); the market map was the odd one out, so
// "pro=149900,pro=1" reported pro MRR at 1 IDR with no error
// anywhere — a plausible-looking revenue number nobody configured,
// and health still counted the market as configured.

import (
	"strings"
	"testing"
)

func TestMarketPriceTiers_DuplicateTierRefusesInsteadOfLastWins(t *testing.T) {
	for _, tc := range []struct{ name, value string }{
		{"conflicting values", "pro=149900,pro=1"},
		{"identical values", "pro=149900,pro=149900"},
		{"duplicate after valid tiers", "plus=74900,pro=149900,plus=1"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("PRICE_TIERS_IDR", tc.value)
			maps, errs := marketPriceTiers()
			if _, ok := maps["IDR"]; ok {
				t.Errorf("duplicate tier in %q: IDR map = %v, want market skipped", tc.value, maps["IDR"])
			}
			err, ok := errs["IDR"]
			if !ok {
				t.Fatalf("duplicate tier in %q: no parse error reported, want refusal", tc.value)
			}
			if !strings.Contains(err.Error(), "duplicate") {
				t.Errorf("duplicate tier in %q: error %q does not name the duplicate", tc.value, err)
			}
		})
	}
}

func TestMarketPriceTiers_DistinctTiersStillParse(t *testing.T) {
	t.Setenv("PRICE_TIERS_IDR", "plus=74900,pro=149900,premium=299900")
	maps, errs := marketPriceTiers()
	if err, ok := errs["IDR"]; ok {
		t.Fatalf("distinct tiers refused: %v", err)
	}
	if got := maps["IDR"]["pro"]; got != 149900 {
		t.Errorf("pro price = %v, want 149900", got)
	}
	if len(maps["IDR"]) != 3 {
		t.Errorf("IDR mappings = %v, want 3 tiers", maps["IDR"])
	}
}
