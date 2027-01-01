package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// TestPaddleWebhook_LogsMaskEmail: paddle webhook/revenue log lines
// printed the buyer's raw email (revenue tenant-not-found, tenant
// created, receipt-email failure), unlike sibling admin/web/contact
// lines that render addresses through maskEmail. Log aggregation
// needs only the masked form. Each arm drives one reachable log line
// and asserts the raw local part never reaches the log while the
// masked form does.
func TestPaddleWebhook_LogsMaskEmail(t *testing.T) {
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
		email := "secretpaddle001@example.com"
		data, err := json.Marshal(map[string]any{
			"id":            "txn_mask_001",
			"status":        "completed",
			"currency_code": "USD",
			"custom_data":   map[string]string{"email": email},
		})
		if err != nil {
			t.Fatal(err)
		}
		out := capture(t, func() {
			paddleCaptureRevenue(app, paddleEvent{EventID: "evt_mask_001", EventType: "transaction.completed", Data: data})
		})
		assertMasked(t, out, email)
	})

	t.Run("tenant created", func(t *testing.T) {
		app, _ := setupDirectApp(t)
		defer app.Cleanup()
		email := "secretpaddle002@example.com"
		out := capture(t, func() {
			if _, err := upsertTenantByEmail(app, email, "", "paddle"); err != nil {
				t.Fatalf("upsertTenantByEmail: %v", err)
			}
		})
		assertMasked(t, out, email)
	})

	t.Run("receipt email failure", func(t *testing.T) {
		resetPaddleDedup()
		setPaddleEnv(t)
		app, se := setupDirectApp(t)
		defer app.Cleanup()
		orig := sendReceiptEmail
		sendReceiptEmail = func(to, key, tier, expires string) error {
			return errors.New("smtp down (simulated)")
		}
		defer func() { sendReceiptEmail = orig }()

		email := "secretpaddle003@example.com"
		body := paddleCreatedBody("evt_mask_003", "sub_mask_003", "cus_mask_003", email, "pri_test_pro")
		header := signPaddle("test-webhook-secret", body, time.Now().Unix())
		req := httptest.NewRequest(http.MethodPost, paddleWebhookPath, strings.NewReader(body))
		req.Header.Set(paddleSignatureHeader, header)
		rec := httptest.NewRecorder()
		mux, _ := se.Router.BuildMux()
		out := capture(t, func() { mux.ServeHTTP(rec, req) })
		if rec.Code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", rec.Code, rec.Body.String())
		}
		assertMasked(t, out, email)
	})
}
