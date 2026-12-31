package main

import (
	"bytes"
	"errors"
	"log"
	"net/http"
	"strings"
	"testing"
)

// TestMidtrans_LogsMaskEmail: midtrans webhook/checkout log lines (and
// the checkout-intent email-disagreement error that feeds the webhook
// provisioning-failed log) printed the buyer's raw email, unlike the
// paddle twins fixed in 22fb488c8 and sibling admin/web lines that
// render addresses through maskEmail. Log aggregation needs only the
// masked form. Each arm drives one reachable site and asserts the raw
// local part never reaches the log/error while the masked form does.
func TestMidtrans_LogsMaskEmail(t *testing.T) {
	capture := func(t *testing.T, fn func()) string {
		t.Helper()
		var buf bytes.Buffer
		origOut := log.Writer()
		log.SetOutput(&buf)
		defer log.SetOutput(origOut)
		fn()
		return buf.String()
	}
	assertMasked := func(t *testing.T, out, email string) {
		t.Helper()
		local := strings.Split(email, "@")[0]
		if strings.Contains(out, email) || strings.Contains(out, local) {
			t.Errorf("log leaked raw email: %q", out)
		}
		if want := maskEmail(email); !strings.Contains(out, want) {
			t.Errorf("log = %q, want masked email %q present", out, want)
		}
	}

	t.Run("revenue tenant not found", func(t *testing.T) {
		app, _ := setupDirectApp(t)
		defer app.Cleanup()
		email := "secretmidtrans001@example.com"
		out := capture(t, func() {
			midtransCaptureRevenue(app, midtransNotification{
				TransactionID: "txn_mask_mt_001",
				OrderID:       "OZ-MASK-MT-001",
				GrossAmount:   "1490000",
				CustomField2:  email,
			})
		})
		assertMasked(t, out, email)
	})

	t.Run("receipt email failure", func(t *testing.T) {
		resetMidtransDedup()
		resetRateLimiters()
		setMidtransEnv(t)
		app, se := setupDirectApp(t)
		defer app.Cleanup()
		orig := sendReceiptEmail
		sendReceiptEmail = func(to, key, tier, expires string) error {
			return errors.New("smtp down (simulated)")
		}
		defer func() { sendReceiptEmail = orig }()

		email := "secretmidtrans002@example.com"
		seedMidtransCheckoutIntent(t, app, "OZ-MASK-MT-002", "plus", "year", "", "1490000", email)
		body := midtransSignedBody("test-midtrans-server-key", "txn_mask_mt_002", "OZ-MASK-MT-002",
			"sub_mask_mt_002", "settlement", "200", "1490000", "plus", email)
		var recCode int
		out := capture(t, func() {
			rec := serveMidtrans(t, se, body)
			recCode = rec.Code
			if rec.Code != http.StatusOK {
				t.Errorf("expected 200, got %d: %s", rec.Code, rec.Body.String())
			}
		})
		if recCode != http.StatusOK {
			t.Fatalf("webhook status = %d, want 200", recCode)
		}
		assertMasked(t, out, email)
	})

	t.Run("snap intent persistence failure", func(t *testing.T) {
		resetRateLimiters()
		setMidtransEnv(t)
		t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year")
		app, se := setupDirectApp(t)
		defer app.Cleanup()
		seedTenant(t, app, "secretmidtrans3", "snap-mask-key-3", "active")
		token := "snap-mask-token-3"
		webOtpStore.createSession(hashWebToken(token), "secretmidtrans3")
		coll, err := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection)
		if err != nil {
			t.Fatalf("intent collection: %v", err)
		}
		if err := app.Delete(coll); err != nil {
			t.Fatalf("drop intent collection: %v", err)
		}
		var recCode int
		out := capture(t, func() {
			rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil,
				`{"tier_key":"plus","period":"month"}`)
			recCode = rec.Code
		})
		if recCode != http.StatusInternalServerError {
			t.Fatalf("snap status = %d, want 500", recCode)
		}
		assertMasked(t, out, "secretmidtrans3@example.com")
	})

	t.Run("snap token creation failure", func(t *testing.T) {
		resetRateLimiters()
		setMidtransEnv(t)
		t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year")
		app, se := setupDirectApp(t)
		defer app.Cleanup()
		seedTenant(t, app, "secretmidtrans4", "snap-mask-key-4", "active")
		token := "snap-mask-token-4"
		webOtpStore.createSession(hashWebToken(token), "secretmidtrans4")
		orig := createMidtransSnap
		createMidtransSnap = func(charge midtransSnapCharge) (midtransSnapResult, error) {
			return midtransSnapResult{}, errors.New("snap down (simulated)")
		}
		defer func() { createMidtransSnap = orig }()
		var recCode int
		out := capture(t, func() {
			rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil,
				`{"tier_key":"plus","period":"month"}`)
			recCode = rec.Code
		})
		if recCode != http.StatusBadGateway {
			t.Fatalf("snap status = %d, want 502", recCode)
		}
		assertMasked(t, out, "secretmidtrans4@example.com")
	})

	t.Run("intent email disagreement error", func(t *testing.T) {
		intent := midtransCheckoutIntent{
			OrderID: "OZ-MASK-MT-005", Tier: "plus", Period: "month",
			Amount: "49000", Status: midtransIntentPending,
		}
		cfEmail := "secretmidtrans005@example.com"
		tenantEmail := "secretmidtrans006@example.com"
		err := intent.verifyAgainstNotification(midtransNotification{
			TransactionID: "txn_mask_mt_005",
			OrderID:       "OZ-MASK-MT-005",
			GrossAmount:   "49000",
			CustomField2:  cfEmail,
		}, tenantEmail)
		if err == nil {
			t.Fatal("verify = nil, want email disagreement refusal")
		}
		assertMasked(t, err.Error(), cfEmail)
		assertMasked(t, err.Error(), tenantEmail)
	})
}
