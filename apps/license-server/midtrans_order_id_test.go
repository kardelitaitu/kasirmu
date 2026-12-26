package main

import (
	"regexp"
	"testing"
)

func TestMidtransOrderIDHas64BitRandomSuffix(t *testing.T) {
	re := regexp.MustCompile(`^OZ-PLUS-\d+-[0-9a-f]{16}$`)
	seen := map[string]bool{}
	for i := 0; i < 50; i++ {
		id := midtransOrderID("plus")
		if !re.MatchString(id) {
			t.Fatalf("order id %q lacks 64-bit random suffix", id)
		}
		seen[id] = true
	}
	if len(seen) < 49 {
		t.Fatalf("order ids not random: %d unique of 50", len(seen))
	}
}
