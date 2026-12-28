package main

// Snap outbound-HTTP refusal tests: the charge request carries the
// Midtrans server key (Basic auth) and the buyer email/order payload,
// addressed to the configured Snap API only. A redirect from that API
// is a misconfiguration or a compromised upstream and must be refused,
// never followed — Go re-sends the body on 307/308 (strings.Reader
// sets GetBody), and a 2xx token minted by the redirect target would
// be handed to the buyer as if Midtrans issued it.

import (
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

func TestCreateMidtransSnapDoesNotFollowRedirect(t *testing.T) {
	var targetHits int
	var targetAuth, targetBody string
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		targetHits++
		targetAuth = r.Header.Get("Authorization")
		body, _ := io.ReadAll(r.Body)
		targetBody = string(body)
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"token":"forged-token","redirect_url":"https://example.invalid/pay"}`))
	}))
	defer target.Close()
	redirector := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+"/snap/v1/transactions", http.StatusTemporaryRedirect)
	}))
	defer redirector.Close()

	t.Setenv("MIDTRANS_SERVER_KEY", "test-server-key")
	t.Setenv("MIDTRANS_SNAP_URL", redirector.URL)

	result, err := createMidtransSnapHTTP(midtransSnapCharge{
		OrderID:     "OZ-PLUS-1-abcdef",
		GrossAmount: "49000",
		TierKey:     "plus",
		Period:      "month",
		Email:       "buyer@example.com",
	})
	if err == nil {
		t.Fatalf("a redirect from the Snap API must be refused, got token %q", result.Token)
	}
	if !strings.Contains(err.Error(), "307") {
		t.Errorf("error should name the redirect status so the misconfiguration is diagnosable: %v", err)
	}
	if targetHits != 0 {
		t.Errorf("redirect target was contacted %d time(s), auth %q, body %q", targetHits, targetAuth, targetBody)
	}
}

func TestCreateMidtransSnapTimesOutOnHungAPI(t *testing.T) {
	// A hung Snap API must not hold the checkout handler goroutine
	// indefinitely: the outbound client carries a bounded timeout.
	release := make(chan struct{})
	hanging := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-release:
		case <-r.Context().Done():
		}
	}))
	defer hanging.Close()
	defer close(release)

	t.Setenv("MIDTRANS_SERVER_KEY", "test-server-key")
	t.Setenv("MIDTRANS_SNAP_URL", hanging.URL)
	original := midtransSnapTimeout
	midtransSnapTimeout = 50 * time.Millisecond
	defer func() { midtransSnapTimeout = original }()

	_, err := createMidtransSnapHTTP(midtransSnapCharge{
		OrderID:     "OZ-PLUS-1-abcdef",
		GrossAmount: "49000",
		TierKey:     "plus",
		Period:      "month",
		Email:       "buyer@example.com",
	})
	if err == nil {
		t.Fatal("a hung Snap API must surface a timeout error, got nil")
	}
}
