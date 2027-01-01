package main

// Unknown or case-variant tier names in a PRICE_TIERS_<CURRENCY> map
// must refuse (skip + report) instead of being silently stored under
// a key no subscription will ever match. The provider maps already
// refuse unknown tiers via knownTierKey (PADDLE_PRICE_TIERS /
// MIDTRANS_PRICE_TIERS: "tiers: free/plus/pro/premium/enterprise");
// the market map was the odd one out, so "Pro=149900" (or a typo
// like "prro=149900") parsed cleanly, health counted the market as
// configured, and every pro subscription silently fell back to the
// USD estimate — the operator's real local price never applied and
// no error appeared anywhere.

import (
	"strings"
	"testing"
)

func TestMarketPriceTiers_UnknownTierRefusesInsteadOfSilentMiss(t *testing.T) {
	for _, tc := range []struct{ name, value string }{
		{"case variant", "Pro=149900"},
		{"upper case", "PRO=149900"},
		{"typo", "prro=149900"},
		{"unknown after valid tiers", "plus=74900,enterprisee=999900"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("PRICE_TIERS_IDR", tc.value)
			maps, errs := marketPriceTiers()
			if _, ok := maps["IDR"]; ok {
				t.Errorf("unknown tier in %q: IDR map = %v, want market skipped", tc.value, maps["IDR"])
			}
			err, ok := errs["IDR"]
			if !ok {
				t.Fatalf("unknown tier in %q: no parse error reported, want refusal", tc.value)
			}
			if !strings.Contains(err.Error(), "unknown tier") {
				t.Errorf("unknown tier in %q: error %q does not name the unknown tier", tc.value, err)
			}
		})
	}
}
