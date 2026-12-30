package main

// Webhook writer stale-snapshot / lock discipline.
//
// The Paddle and Midtrans webhook handlers fetched license_keys and
// subscriptions rows with no lock, computed from that snapshot, then
// saved the WHOLE record. The activate/renew/addon-admin paths mutate
// the same license_keys row while holding activationLocks for the key,
// and the admin/pause/resume/feature-grant paths mutate the same
// subscriptions row while holding tenantLocks for the tenant — so a
// webhook write racing either one overwrote it with the stale row: a
// just-activated key silently reverted to status=unused (and could be
// activated again), a concurrently added paid add-on vanished, or an
// admin pause was overwritten back to grace_period, resurrecting
// entitlement. Webhook writers must serialize on the same locks
// (tenant -> key order, mirroring activate/renew) and re-fetch the row
// only under the lock.

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

type webhookLockResult struct {
	code int
	body string
}

// assertWebhookWaits fails if the webhook goroutine completes while the
// caller still holds the lock it must serialize on (the addon-admin
// lock test's window; a correctly locked handler cannot complete at
// all until the lock is released).
func assertWebhookWaits(t *testing.T, done chan webhookLockResult, what string) {
	t.Helper()
	select {
	case r := <-done:
		t.Fatalf("%s completed (%d: %s) while lock held — not serialized", what, r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}
}

func awaitWebhook(t *testing.T, done chan webhookLockResult, what string) webhookLockResult {
	t.Helper()
	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("%s: expected 200, got %d: %s", what, r.code, r.body)
		}
		return r
	case <-time.After(10 * time.Second):
		t.Fatalf("%s did not complete after lock released", what)
		return webhookLockResult{}
	}
}

// TestPaddleWebhookUpdate_SerializesOnKeyLockAndKeepsFreshRow holds the
// per-key lock the way a concurrent activate/addon writer does, asserts
// a subscription.updated webhook waits for it, lands an activation plus
// a paid add-on under the lock, then releases and asserts the update
// applied to the fresh row: tier synced, activated status and add-on
// kept (not rewound to the stale snapshot).
func TestPaddleWebhookUpdate_SerializesOnKeyLockAndKeepsFreshRow(t *testing.T) {
	resetPaddleDedup()
	setPaddleEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	provisionForEvents(t, app, se, "sub_wlock_001")
	keyRec, err := app.FindFirstRecordByData("license_keys", "paddle_sub_id", "sub_wlock_001")
	if err != nil {
		t.Fatalf("provisioned key lookup: %v", err)
	}
	key := keyRec.GetString("key")

	body := fmt.Sprintf(`{
  "event_id": "evt_wlock_upd_001",
  "event_type": "subscription.updated",
  "data": {
    "id": "sub_wlock_001",
    "status": "active",
    "customer_id": "cus_lc_001",
    "items": [{"price": {"id": "pri_test_premium", "product_id": "pro_test"}, "quantity": 1}],
    "current_billing_period": {"starts_at": %q, "ends_at": %q}
  }
}`, time.Now().UTC().Format(time.RFC3339),
		time.Now().UTC().AddDate(2, 0, 0).Format(time.RFC3339))
	header := signPaddle("test-webhook-secret", body, time.Now().Unix())
	mux, _ := se.Router.BuildMux()

	unlock := activationLocks.lock(key)
	done := make(chan webhookLockResult, 1)
	go func() {
		req := httptest.NewRequest(http.MethodPost, paddleWebhookPath, strings.NewReader(body))
		req.Header.Set(paddleSignatureHeader, header)
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, req)
		done <- webhookLockResult{rec.Code, rec.Body.String()}
	}()
	assertWebhookWaits(t, done, "paddle subscription.updated")

	// An activation and a paid add-on land under the key lock.
	fresh, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		unlock()
		t.Fatalf("key lookup: %v", err)
	}
	fresh.Set("status", "activated")
	fresh.Set("addons", `["priority_support"]`)
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land concurrent write: %v", err)
	}
	unlock()
	awaitWebhook(t, done, "paddle subscription.updated")

	got, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("reload key: %v", err)
	}
	if got.GetString("status") != "activated" {
		t.Errorf("status = %q, want activated (fresh activation kept, not stale snapshot)", got.GetString("status"))
	}
	if !strings.Contains(got.GetString("addons"), "priority_support") {
		t.Errorf("addons = %s, want priority_support present (paid add-on not lost)", got.GetString("addons"))
	}
	if got.GetString("tier_key") != "premium" {
		t.Errorf("tier_key = %q, want premium (webhook update still applied)", got.GetString("tier_key"))
	}
}

// TestMidtransWebhookRenewal_SerializesOnKeyLockAndKeepsFreshRow is the
// Midtrans twin: a recurring settlement refreshing the existing key
// must wait for the per-key lock and apply to the fresh row.
func TestMidtransWebhookRenewal_SerializesOnKeyLockAndKeepsFreshRow(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	seedMidtransCheckoutIntent(t, app, "OZ-PLUS-1755-WL1", "plus", "year", "", "1490000", "wlock@example.com")
	rec1 := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", "txn_mt_wl01",
		"OZ-PLUS-1755-WL1", "sub_mt_wl01", "settlement", "200", "1490000", "plus", "wlock@example.com"))
	if rec1.Code != http.StatusOK {
		t.Fatalf("expected 200 on first charge, got %d: %s", rec1.Code, rec1.Body.String())
	}
	keyRec, err := app.FindFirstRecordByData("license_keys", "midtrans_sub_id", "sub_mt_wl01")
	if err != nil {
		t.Fatalf("minted key lookup: %v", err)
	}
	key := keyRec.GetString("key")

	unlock := activationLocks.lock(key)
	done := make(chan webhookLockResult, 1)
	go func() {
		rec := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", "txn_mt_wl02",
			"OZ-PLUS-1756-WL2", "sub_mt_wl01", "settlement", "200", "1490000", "plus", "wlock@example.com"))
		done <- webhookLockResult{rec.Code, rec.Body.String()}
	}()
	assertWebhookWaits(t, done, "midtrans renewal settlement")

	fresh, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		unlock()
		t.Fatalf("key lookup: %v", err)
	}
	fresh.Set("status", "activated")
	fresh.Set("addons", `["extra_storage"]`)
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land concurrent write: %v", err)
	}
	unlock()
	awaitWebhook(t, done, "midtrans renewal settlement")

	got, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("reload key: %v", err)
	}
	if got.GetString("status") != "activated" {
		t.Errorf("status = %q, want activated (fresh activation kept, not stale snapshot)", got.GetString("status"))
	}
	if !strings.Contains(got.GetString("addons"), "extra_storage") {
		t.Errorf("addons = %s, want extra_storage present (paid add-on not lost)", got.GetString("addons"))
	}
	if got.GetString("midtrans_order_id") != "OZ-PLUS-1756-WL2" {
		t.Errorf("midtrans_order_id = %q, want refreshed order (webhook update still applied)", got.GetString("midtrans_order_id"))
	}
}

// TestPaddleWebhookCancel_SerializesOnTenantLockAndKeepsAdminPause
// holds the per-tenant lock the way the admin pause path does, lands
// the pause under it, and asserts the canceled webhook then applies to
// the fresh subscription row: the terminal paused status is left
// untouched instead of being overwritten back to grace_period.
func TestPaddleWebhookCancel_SerializesOnTenantLockAndKeepsAdminPause(t *testing.T) {
	resetPaddleDedup()
	setPaddleEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	provisionForEvents(t, app, se, "sub_wlock_002")
	subRec, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_wlock_002")
	if err != nil {
		t.Fatalf("provisioned subscription lookup: %v", err)
	}
	tenantID := subRec.GetString("tenant_id")

	body := fmt.Sprintf(`{
  "event_id": "evt_wlock_can_001",
  "event_type": "subscription.canceled",
  "data": {
    "id": "sub_wlock_002",
    "status": "canceled",
    "customer_id": "cus_lc_001",
    "items": [{"price": {"id": "pri_test_pro", "product_id": "pro_test"}, "quantity": 1}],
    "scheduled_change": {"effective_at": %q, "status": "active"}
  }
}`, time.Now().UTC().AddDate(0, 1, 0).Format(time.RFC3339))
	header := signPaddle("test-webhook-secret", body, time.Now().Unix())
	mux, _ := se.Router.BuildMux()

	unlock := tenantLocks.lock(tenantID)
	done := make(chan webhookLockResult, 1)
	go func() {
		req := httptest.NewRequest(http.MethodPost, paddleWebhookPath, strings.NewReader(body))
		req.Header.Set(paddleSignatureHeader, header)
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, req)
		done <- webhookLockResult{rec.Code, rec.Body.String()}
	}()
	assertWebhookWaits(t, done, "paddle subscription.canceled")

	// An admin pause lands under the tenant lock.
	fresh, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_wlock_002")
	if err != nil {
		unlock()
		t.Fatalf("subscription lookup: %v", err)
	}
	fresh.Set("status", "paused")
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land concurrent pause: %v", err)
	}
	unlock()
	awaitWebhook(t, done, "paddle subscription.canceled")

	got, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_wlock_002")
	if err != nil {
		t.Fatalf("reload subscription: %v", err)
	}
	if got.GetString("status") != "paused" {
		t.Errorf("status = %q, want paused (admin pause kept, not overwritten to grace_period)", got.GetString("status"))
	}
}

// TestMidtransWebhookCancel_SerializesOnTenantLockAndKeepsAdminPause is
// the Midtrans twin for the failed-charge grace write.
func TestMidtransWebhookCancel_SerializesOnTenantLockAndKeepsAdminPause(t *testing.T) {
	resetMidtransDedup()
	resetRateLimiters()
	setMidtransEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()

	seedMidtransCheckoutIntent(t, app, "OZ-PLUS-1755-WL3", "plus", "year", "", "1490000", "wlock2@example.com")
	rec1 := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", "txn_mt_wl03",
		"OZ-PLUS-1755-WL3", "sub_mt_wl02", "settlement", "200", "1490000", "plus", "wlock2@example.com"))
	if rec1.Code != http.StatusOK {
		t.Fatalf("expected 200 on settled charge, got %d: %s", rec1.Code, rec1.Body.String())
	}
	subRec, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", "sub_mt_wl02")
	if err != nil {
		t.Fatalf("provisioned subscription lookup: %v", err)
	}
	tenantID := subRec.GetString("tenant_id")

	unlock := tenantLocks.lock(tenantID)
	done := make(chan webhookLockResult, 1)
	go func() {
		rec := serveMidtrans(t, se, midtransSignedBody("test-midtrans-server-key", "txn_mt_wl04",
			"OZ-PLUS-1755-WL4", "sub_mt_wl02", "cancel", "410", "1490000", "plus", "wlock2@example.com"))
		done <- webhookLockResult{rec.Code, rec.Body.String()}
	}()
	assertWebhookWaits(t, done, "midtrans cancel notification")

	fresh, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", "sub_mt_wl02")
	if err != nil {
		unlock()
		t.Fatalf("subscription lookup: %v", err)
	}
	fresh.Set("status", "paused")
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land concurrent pause: %v", err)
	}
	unlock()
	awaitWebhook(t, done, "midtrans cancel notification")

	got, err := app.FindFirstRecordByData("subscriptions", "midtrans_sub_id", "sub_mt_wl02")
	if err != nil {
		t.Fatalf("reload subscription: %v", err)
	}
	if got.GetString("status") != "paused" {
		t.Errorf("status = %q, want paused (admin pause kept, not overwritten to grace_period)", got.GetString("status"))
	}
}
