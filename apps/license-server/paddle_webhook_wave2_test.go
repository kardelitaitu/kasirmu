package main

// Wave-2 coverage for paddle_webhook.go: refusal/state branches the
// provisioning happy paths do not reach — malformed signature groups,
// customer-fetch failures, revenue/adjustment capture decisions, and
// downgrade monotonicity/terminal handling. Every case asserts the
// observable state (records, status, amounts), not just that code ran.

import (
	"encoding/json"
	"fmt"
	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

func TestPaddleDedupExpiredEntryAndNilInflight(t *testing.T) {
	// A store whose inflight map was never initialised (zero value) and
	// whose remembered event has expired must still claim: the expired
	// entry is purged (a redelivery after the TTL re-enters) and the
	// nil map is repaired instead of panicking.
	s := &paddleDedupStore{events: map[string]time.Time{
		"evt_expired": time.Now().Add(-time.Hour),
		"evt_live":    time.Now().Add(time.Hour),
	}}
	if !s.claim("evt_expired") {
		t.Fatal("expired dedup entry must not block a redelivery")
	}
	if _, ok := s.events["evt_expired"]; ok {
		t.Error("expired entry should have been purged on claim")
	}
	if s.claim("evt_live") {
		t.Error("live remembered entry must still block")
	}
	if s.claim("evt_expired") {
		t.Error("in-flight claim must block a concurrent duplicate")
	}
}

func TestVerifyPaddleSignatureMalformedGroups(t *testing.T) {
	body := []byte(`{"event_id":"evt_sig"}`)
	secret := "sig-secret"
	valid := signPaddle(secret, string(body), time.Now().Unix())
	cases := []struct {
		name   string
		header string
		secret string
		want   bool
	}{
		{"empty header", "", secret, false},
		{"empty secret", valid, "", false},
		{"no pairs", "garbage", secret, false},
		{"pair without equals then valid group", "junk " + valid, secret, true},
		{"missing ts", "h1=abc", secret, false},
		{"missing h1", fmt.Sprintf("ts=%d", time.Now().Unix()), secret, false},
		{"empty ts", "ts=;h1=abc", secret, false},
		{"non-integer ts", "ts=soon;h1=abc", secret, false},
		{"future beyond window", signPaddle(secret, string(body), time.Now().Add(time.Hour).Unix()), secret, false},
		{"short h1 before valid h1", strings.Replace(valid, "h1=", "h1=short;h1=", 1), secret, true},
		{"unknown pair ignored", strings.Replace(valid, ";", ";v1=zzz;", 1), secret, true},
	}
	for _, tc := range cases {
		if got := verifyPaddleSignature(tc.header, body, tc.secret); got != tc.want {
			t.Errorf("%s: verifyPaddleSignature = %v, want %v", tc.name, got, tc.want)
		}
	}
}

func TestFetchPaddleCustomerRefusalsAndSuccess(t *testing.T) {
	// No API key / no customer id: no call is even attempted.
	t.Setenv("PADDLE_API_KEY", "")
	if got := fetchPaddleCustomerHTTP("ctm_1"); got != "" {
		t.Errorf("no API key: got %q, want empty", got)
	}
	t.Setenv("PADDLE_API_KEY", "test-api-key")
	if got := fetchPaddleCustomerHTTP(""); got != "" {
		t.Errorf("empty customer id: got %q, want empty", got)
	}
	// A base URL outside the Paddle allowlist must never receive the key.
	t.Setenv("PADDLE_API_URL", "https://evil.example.com")
	if got := fetchPaddleCustomerHTTP("ctm_1"); got != "" {
		t.Errorf("unlisted base: got %q, want empty", got)
	}

	// Non-200 and malformed-JSON answers resolve no email.
	for _, tc := range []struct {
		name    string
		handler http.HandlerFunc
	}{
		{"server error", func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(http.StatusBadGateway) }},
		{"malformed json", func(w http.ResponseWriter, r *http.Request) { _, _ = w.Write([]byte("{nope")) }},
	} {
		srv := httptest.NewServer(tc.handler)
		t.Setenv("PADDLE_API_URL", srv.URL)
		if got := fetchPaddleCustomerHTTP("ctm_1"); got != "" {
			t.Errorf("%s: got %q, want empty", tc.name, got)
		}
		srv.Close()
	}

	// A dead API (connection refused) resolves no email, not a hang/panic.
	dead := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {}))
	deadURL := dead.URL
	dead.Close()
	t.Setenv("PADDLE_API_URL", deadURL)
	if got := fetchPaddleCustomerHTTP("ctm_1"); got != "" {
		t.Errorf("dead API: got %q, want empty", got)
	}

	// Success: email is normalised, the key rides as Bearer, and the
	// customer id is path-escaped so it cannot traverse the API path.
	var gotAuth, gotPath string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		gotAuth = r.Header.Get("Authorization")
		gotPath = r.URL.EscapedPath()
		_, _ = w.Write([]byte(`{"data":{"id":"ctm_1","email":"  Buyer@Example.COM "}}`))
	}))
	defer srv.Close()
	t.Setenv("PADDLE_API_URL", srv.URL)
	if got := fetchPaddleCustomerHTTP("ctm/1"); got != "buyer@example.com" {
		t.Errorf("success: got %q, want normalised buyer@example.com", got)
	}
	if gotAuth != "Bearer test-api-key" {
		t.Errorf("auth header = %q, want Bearer test-api-key", gotAuth)
	}
	if gotPath != "/customers/ctm%2F1" {
		t.Errorf("path = %q, want escaped /customers/ctm%%2F1", gotPath)
	}
}

func TestResolvePaddleEmailPrecedence(t *testing.T) {
	orig := fetchPaddleCustomer
	defer func() { fetchPaddleCustomer = orig }()
	fetchPaddleCustomer = func(customerID string) string {
		if customerID == "ctm_fetch" {
			return " Fetched@Example.com "
		}
		return ""
	}
	cases := []struct {
		name string
		sub  *paddleSubscription
		want string
	}{
		{"custom_data wins", &paddleSubscription{
			CustomData: map[string]string{"email": " Custom@Example.com "},
			Customer:   &paddleCustomer{Email: "embedded@example.com"},
			CustomerID: "ctm_fetch",
		}, "custom@example.com"},
		{"embedded customer next", &paddleSubscription{
			Customer:   &paddleCustomer{Email: " Embedded@Example.com "},
			CustomerID: "ctm_fetch",
		}, "embedded@example.com"},
		{"blank embedded falls to fetch", &paddleSubscription{
			Customer:   &paddleCustomer{Email: "  "},
			CustomerID: "ctm_fetch",
		}, "fetched@example.com"},
		{"unresolvable", &paddleSubscription{CustomerID: "ctm_unknown"}, ""},
	}
	for _, tc := range cases {
		if got := resolvePaddleEmail(tc.sub); got != tc.want {
			t.Errorf("%s: resolvePaddleEmail = %q, want %q", tc.name, got, tc.want)
		}
	}
}

func TestPaddleTierForPriceMalformedEnvAndStatusMap(t *testing.T) {
	t.Setenv("PADDLE_PRICE_TIERS", "not-a-price-map")
	if _, _, _, ok := paddleTierForPrice("pri_test_pro"); ok {
		t.Error("malformed price map must resolve no tier (provisioning 500s, never guesses)")
	}
	for status, want := range map[string]string{
		"active": "active", "trialing": "active",
		"past_due": "grace_period", "paused": "grace_period", "canceled": "grace_period",
	} {
		if got, ok := mapPaddleStatus(status); !ok || got != want {
			t.Errorf("mapPaddleStatus(%q) = (%q, %v), want (%q, true)", status, got, ok, want)
		}
	}
	for _, status := range []string{"", "mystery", "ACTIVE"} {
		if _, ok := mapPaddleStatus(status); ok {
			t.Errorf("mapPaddleStatus(%q) must fail closed", status)
		}
	}
}

func TestSendReceiptEmailSMTPRefusals(t *testing.T) {
	t.Setenv("OZ_SMTP_HOST", "")
	if err := sendReceiptEmailSMTP("buyer@example.com", "OZ-PRO-AAAA", "pro", "2027-01-01T00:00:00Z"); err == nil {
		t.Fatal("missing SMTP host must error (caller logs it non-fatally)")
	}
	// Configured but unreachable relay: defaults for port/from are
	// applied and the dial failure surfaces as an error, never a panic
	// or a silent success.
	t.Setenv("OZ_SMTP_HOST", "127.0.0.1")
	t.Setenv("OZ_SMTP_PORT", "")
	t.Setenv("OZ_SMTP_FROM", "")
	t.Setenv("OZ_SMTP_USER", "")
	t.Setenv("OZ_SMTP_PASSWORD", "")
	if err := sendReceiptEmailSMTP("buyer@example.com", "OZ-PRO-AAAA", "pro", "2027-01-01T00:00:00Z"); err == nil {
		t.Fatal("unreachable relay must error")
	}
}

func TestPaddleWebhookMalformedAndDispatchFailures(t *testing.T) {
	resetPaddleDedup()
	setPaddleEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	// Signed but malformed JSON / missing event_id: 400, nothing recorded.
	for name, body := range map[string]string{
		"malformed":     `{"event_id":`,
		"missing event": `{"event_type":"subscription.created","data":{"id":"sub_x"}}`,
	} {
		if rec := sendPaddleEvent(t, se, body); rec.Code != http.StatusBadRequest {
			t.Errorf("%s: got %d, want 400 (%s)", name, rec.Code, rec.Body.String())
		}
	}
	// Oversized body is refused at read time, before signature work.
	big := `{"event_id":"evt_big","event_type":"customer.created","data":{"pad":"` + strings.Repeat("x", 300*1024) + `"}}`
	if rec := sendPaddleEvent(t, se, big); rec.Code != http.StatusBadRequest {
		t.Errorf("oversized: got %d, want 400", rec.Code)
	}

	// Dispatch arms whose payload cannot decode answer 500 (Paddle
	// retries) and must not burn the event_id: a redelivery re-enters
	// and fails the same way instead of answering "duplicate".
	for _, eventType := range []string{
		"subscription.canceled", "subscription.resumed",
		"subscription.payment_refunded", "transaction.refunded",
	} {
		body := fmt.Sprintf(`{"event_id":"evt_bad_%s","event_type":%q,"data":"not-an-entity"}`,
			strings.ReplaceAll(eventType, ".", "_"), eventType)
		for attempt := 1; attempt <= 2; attempt++ {
			rec := sendPaddleEvent(t, se, body)
			if rec.Code != http.StatusInternalServerError {
				t.Fatalf("%s attempt %d: got %d, want 500 (%s)", eventType, attempt, rec.Code, rec.Body.String())
			}
		}
	}
	// payment_failed is acknowledged and records no revenue.
	body := `{"event_id":"evt_pf_001","event_type":"transaction.payment_failed","data":{"id":"txn_pf_001","status":"payment_failed"}}`
	if rec := sendPaddleEvent(t, se, body); rec.Code != http.StatusOK {
		t.Fatalf("payment_failed: got %d, want 200 ack", rec.Code)
	}
	if n := countRecords(t, app, "revenue_events"); n != 0 {
		t.Errorf("payment_failed recorded %d revenue events, want 0", n)
	}
}

func TestPaddleParseTotalsAndTransactionTier(t *testing.T) {
	if _, err := parsePaddleSubscription(paddleEvent{Data: json.RawMessage(`"x"`)}); err == nil {
		t.Error("non-object subscription data must error")
	}
	if _, err := parsePaddleSubscription(paddleEvent{Data: json.RawMessage(`{"status":"active"}`)}); err == nil {
		t.Error("subscription without id must error")
	}
	if _, err := parsePaddleTransaction(paddleEvent{Data: json.RawMessage(`"x"`)}); err == nil {
		t.Error("non-object transaction data must error")
	}
	if _, err := parsePaddleTransaction(paddleEvent{Data: json.RawMessage(`{"status":"completed"}`)}); err == nil {
		t.Error("transaction without id must error")
	}

	mkTxn := func(raw string) *paddleTransaction {
		t.Helper()
		txn, err := parsePaddleTransaction(paddleEvent{Data: json.RawMessage(raw)})
		if err != nil {
			t.Fatalf("parse %s: %v", raw, err)
		}
		return txn
	}
	if got := paddleTransactionTotalCents(mkTxn(`{"id":"t1","totals":{"grand_total":1234,"total":999}}`)); got != 1234 {
		t.Errorf("grand_total wins: got %d, want 1234", got)
	}
	if got := paddleTransactionTotalCents(mkTxn(`{"id":"t2","totals":{"total":999}}`)); got != 999 {
		t.Errorf("total fallback: got %d, want 999", got)
	}
	if got := paddleTransactionTotalCents(mkTxn(`{"id":"t3","items":[{"totals":{"total":400}},{"totals":{"total":600}},{"price":{"id":"pri_x"}}]}`)); got != 1000 {
		t.Errorf("item sum: got %d, want 1000", got)
	}
	if got := paddleTransactionTotalCents(mkTxn(`{"id":"t4"}`)); got != 0 {
		t.Errorf("no totals: got %d, want 0", got)
	}

	setPaddleEnv(t)
	txn := mkTxn(`{"id":"t5","items":[{"price":{"id":"pri_unmapped"}},{"price":{"id":"pri_test_pro"}}]}`)
	if got := paddleTransactionTier(txn); got != "pro" {
		t.Errorf("tier from second item: got %q, want pro", got)
	}
	if got := paddleTransactionTier(mkTxn(`{"id":"t6","items":[{"price":{"id":"pri_unmapped"}}]}`)); got != "" {
		t.Errorf("unmapped tier: got %q, want empty", got)
	}
	t.Setenv("PADDLE_PRICE_TIERS", "broken")
	if got := paddleTransactionTier(txn); got != "" {
		t.Errorf("malformed map tier: got %q, want empty", got)
	}
}

func TestSubscriptionTimesBranches(t *testing.T) {
	now := time.Now().UTC()
	parse := func(s string) time.Time {
		t.Helper()
		tm, err := time.Parse(time.RFC3339, s)
		if err != nil {
			t.Fatalf("parse %q: %v", s, err)
		}
		return tm
	}
	// Billing period present but unparseable: keep now/tier defaults
	// rather than persisting garbage dates.
	sub := &paddleSubscription{}
	sub.CurrentBillingPeriod = &struct {
		StartsAt string `json:"starts_at"`
		EndsAt   string `json:"ends_at"`
	}{StartsAt: "not-a-date", EndsAt: "also-not"}
	starts, expires := subscriptionTimes(sub, "pro")
	if d := parse(starts).Sub(now); d < -time.Minute || d > time.Minute {
		t.Errorf("bad period start should fall back to now, got %s", starts)
	}
	if !parse(expires).After(now.AddDate(0, 11, 0)) {
		t.Errorf("bad period end should fall back to tier expiry, got %s", expires)
	}
	// Billing-cycle cadences (the fallback when no period is sent).
	for _, tc := range []struct {
		interval string
		freq     int
		wantDays int // approximate, checked with slack below
	}{
		{"day", 3, 3}, {"week", 2, 14}, {"year", 1, 365}, {"month", 2, 60}, {"fortnight", 1, 30}, {"month", 0, 30}, {"month", -2, 30},
	} {
		s := &paddleSubscription{}
		s.BillingCycle = &struct {
			Interval  string `json:"interval"`
			Frequency int    `json:"frequency"`
		}{Interval: tc.interval, Frequency: tc.freq}
		_, exp := subscriptionTimes(s, "pro")
		days := int(parse(exp).Sub(now).Hours() / 24)
		if days < tc.wantDays-3 || days > tc.wantDays+3 {
			t.Errorf("cycle %s x%d: expiry in %d days, want ~%d", tc.interval, tc.freq, days, tc.wantDays)
		}
	}
}

func TestPaddleCaptureRevenueAndAdjustmentStates(t *testing.T) {
	resetPaddleDedup()
	setPaddleEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()
	provisionForEvents(t, app, se, "sub_rev_001") // tenant lc@example.com, tier pro

	// Completed transaction with embedded-customer email, item-sum
	// total and a subscription id: one revenue row with tier + notes.
	ev := paddleEvent{EventID: "evt_rev_001", EventType: "transaction.completed",
		Data: json.RawMessage(`{"id":"txn_rev_001","status":"completed","subscription_id":"sub_rev_001","customer":{"email":"LC@Example.com"},"items":[{"price":{"id":"pri_test_pro"},"totals":{"total":999}}]}`)}
	paddleCaptureRevenue(app, ev)
	row, err := app.FindFirstRecordByData("revenue_events", "event_id", "evt_rev_001")
	if err != nil {
		t.Fatalf("revenue row not recorded: %v", err)
	}
	if row.GetString("tier_key") != "pro" || row.GetFloat("amount_usd") != 9.99 ||
		!strings.Contains(row.GetString("notes"), "subscription_id=sub_rev_001") {
		t.Errorf("revenue row = tier %q amount %v notes %q", row.GetString("tier_key"), row.GetFloat("amount_usd"), row.GetString("notes"))
	}
	// Refusals record nothing: non-completed, no email, unknown tenant,
	// undecodable payload.
	for i, data := range []string{
		`{"id":"txn_rev_x","status":"billed","custom_data":{"email":"lc@example.com"},"totals":{"grand_total":999}}`,
		`{"id":"txn_rev_x","status":"completed","totals":{"grand_total":999}}`,
		`{"id":"txn_rev_x","status":"completed","custom_data":{"email":"ghost@example.com"},"totals":{"grand_total":999}}`,
		`"not-a-transaction"`,
	} {
		paddleCaptureRevenue(app, paddleEvent{EventID: fmt.Sprintf("evt_rev_bad_%d", i), Data: json.RawMessage(data)})
	}
	if n := countRecords(t, app, "revenue_events"); n != 1 {
		t.Errorf("revenue_events = %d, want exactly the one valid capture", n)
	}

	// Adjustment: embedded email + positive total records; zero total
	// and undecodable payloads record nothing.
	paddleCaptureAdjustment(app, paddleEvent{EventID: "evt_adj_001",
		Data: json.RawMessage(`{"id":"txn_adj_001","subscription_id":"sub_rev_001","customer":{"email":"lc@example.com"},"totals":{"grand_total":500}}`)}, "refund")
	adj, err := app.FindFirstRecordByData("revenue_adjustments", "event_id", "evt_adj_001")
	if err != nil {
		t.Fatalf("adjustment row not recorded: %v", err)
	}
	if adj.GetFloat("amount_usd") != 5.00 || adj.GetString("tenant_id") == "" {
		t.Errorf("adjustment = amount %v tenant %q", adj.GetFloat("amount_usd"), adj.GetString("tenant_id"))
	}
	paddleCaptureAdjustment(app, paddleEvent{EventID: "evt_adj_zero",
		Data: json.RawMessage(`{"id":"txn_adj_002","custom_data":{"email":"lc@example.com"}}`)}, "refund")
	paddleCaptureAdjustment(app, paddleEvent{EventID: "evt_adj_bad", Data: json.RawMessage(`"x"`)}, "refund")
	if n := countRecords(t, app, "revenue_adjustments"); n != 1 {
		t.Errorf("revenue_adjustments = %d, want exactly the one valid adjustment", n)
	}

	// Subscription-refund adjustment: price-mapped tier prices the row;
	// an unmapped price falls back to the local subscription's tier;
	// neither source means no row (never a guessed amount).
	paddleSubscriptionRefundAdjustment(app, paddleEvent{EventID: "evt_sra_001",
		Data: json.RawMessage(`{"id":"sub_rev_001","items":[{"price":{"id":"pri_test_premium"}}]}`)})
	row, err = app.FindFirstRecordByData("revenue_adjustments", "event_id", "evt_sra_001")
	if err != nil {
		t.Fatalf("subscription refund adjustment not recorded: %v", err)
	}
	if want := TierPriceUSD["premium"]; row.GetFloat("amount_usd") != want {
		t.Errorf("premium-priced adjustment = %v, want %v", row.GetFloat("amount_usd"), want)
	}
	paddleSubscriptionRefundAdjustment(app, paddleEvent{EventID: "evt_sra_002",
		Data: json.RawMessage(`{"id":"sub_rev_001","items":[{"price":{"id":"pri_unmapped"}}]}`)})
	row, err = app.FindFirstRecordByData("revenue_adjustments", "event_id", "evt_sra_002")
	if err != nil {
		t.Fatalf("fallback adjustment not recorded: %v", err)
	}
	if want := TierPriceUSD["pro"]; row.GetFloat("amount_usd") != want {
		t.Errorf("local-tier fallback adjustment = %v, want %v (pro)", row.GetFloat("amount_usd"), want)
	}
	paddleSubscriptionRefundAdjustment(app, paddleEvent{EventID: "evt_sra_003",
		Data: json.RawMessage(`{"id":"sub_ghost","items":[{"price":{"id":"pri_unmapped"}}]}`)})
	paddleSubscriptionRefundAdjustment(app, paddleEvent{EventID: "evt_sra_004", Data: json.RawMessage(`{"items":[]}`)})
	if n := countRecords(t, app, "revenue_adjustments"); n != 3 {
		t.Errorf("revenue_adjustments = %d, want 3 (no guessed rows)", n)
	}
}

func TestPaddleProvisionRefusalsAndGraceNoPeriod(t *testing.T) {
	resetPaddleDedup()
	setPaddleEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()
	origFetch := fetchPaddleCustomer
	fetchPaddleCustomer = func(string) string { return "" }
	defer func() { fetchPaddleCustomer = origFetch }()

	// Direct refusal arms: undecodable, no priced items, bundle claim
	// on a plain price, interval/period disagreement, no email.
	refusals := map[string]string{
		"undecodable":    `"x"`,
		"no items":       `{"id":"sub_r1","status":"active","custom_data":{"email":"r@example.com"}}`,
		"bundle tamper":  `{"id":"sub_r2","status":"active","custom_data":{"email":"r@example.com","bundle":"restaurant_starter"},"items":[{"price":{"id":"pri_test_pro"}}]}`,
		"interval drift": `{"id":"sub_r3","status":"active","custom_data":{"email":"r@example.com"},"billing_cycle":{"interval":"month","frequency":1},"items":[{"price":{"id":"pri_test_pro"}}]}`,
		"no email":       `{"id":"sub_r4","status":"active","customer_id":"ctm_none","items":[{"price":{"id":"pri_test_pro"}}]}`,
		"invalid email":  `{"id":"sub_r5","status":"active","custom_data":{"email":"not-an-email"},"items":[{"price":{"id":"pri_test_pro"}}]}`,
	}
	for name, data := range refusals {
		if err := paddleProvision(app, paddleEvent{EventID: "evt_" + name, Data: json.RawMessage(data)}, true); err == nil {
			t.Errorf("%s: paddleProvision succeeded, want refusal", name)
		}
	}
	if n := countRecords(t, app, "subscriptions"); n != 0 {
		t.Fatalf("refusals persisted %d subscriptions, want 0", n)
	}

	// Canceled snapshot with NO billing period: grace must expire now,
	// not after an invented full cycle.
	body := `{"event_id":"evt_gnp_001","event_type":"subscription.created","data":{"id":"sub_gnp_001","status":"canceled","customer_id":"cus_1","custom_data":{"email":"gnp@example.com"},"billing_cycle":{"interval":"year","frequency":1},"items":[{"price":{"id":"pri_test_pro"}}]}}`
	if rec := sendPaddleEvent(t, se, body); rec.Code != http.StatusOK {
		t.Fatalf("canceled no-period provision: %d %s", rec.Code, rec.Body.String())
	}
	subRec, err := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_gnp_001")
	if err != nil {
		t.Fatalf("subscription: %v", err)
	}
	if subRec.GetString("status") != "grace_period" {
		t.Errorf("status = %q, want grace_period", subRec.GetString("status"))
	}
	if exp := subRec.GetDateTime("expires_at").Time(); exp.After(time.Now().Add(time.Hour)) {
		t.Errorf("no-period canceled expiry %v invents a paid cycle", exp)
	}
}

func TestUpsertTenantByEmailPhoneAndInvalidEmail(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	tenant, err := upsertTenantByEmail(app, "phone@example.com", "+628123", "paddle")
	if err != nil {
		t.Fatalf("create with phone: %v", err)
	}
	if tenant.GetString("phone") != "+628123" {
		t.Errorf("phone = %q, want stored checkout phone", tenant.GetString("phone"))
	}
	// A later purchase must not overwrite a known phone.
	again, err := upsertTenantByEmail(app, "phone@example.com", "+629999", "midtrans")
	if err != nil || again.Id != tenant.Id || again.GetString("phone") != "+628123" {
		t.Errorf("re-upsert = (%v, %v), phone %q; want same tenant, phone kept", again, err, again.GetString("phone"))
	}
	// Placeholder phone is backfilled when a checkout supplies one.
	seedPaddleTenant(t, app, "backfill@example.com")
	filled, err := upsertTenantByEmail(app, "backfill@example.com", "+628777", "paddle")
	if err != nil || filled.GetString("phone") != "+628777" {
		t.Errorf("backfill = phone %q err %v, want +628777", filled.GetString("phone"), err)
	}
	// An invalid email cannot persist a tenant (fail closed, no row).
	if _, err := upsertTenantByEmail(app, "not-an-email", "", "paddle"); err == nil {
		t.Error("invalid email tenant must error")
	}
}

func TestPaddleUpdateGraceDowngradeStateGuards(t *testing.T) {
	resetPaddleDedup()
	setPaddleEnv(t)
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	restore := stubReceiptEmail(t, new(string))
	defer restore()
	provisionForEvents(t, app, se, "sub_guard_001")

	// Interval/period disagreement on update: 500, record untouched.
	body := `{"event_id":"evt_guard_upd","event_type":"subscription.updated","data":{"id":"sub_guard_001","status":"active","billing_cycle":{"interval":"month","frequency":1},"items":[{"price":{"id":"pri_test_pro"}}]}}`
	if rec := sendPaddleEvent(t, se, body); rec.Code != http.StatusInternalServerError {
		t.Fatalf("interval-drift update: got %d, want 500", rec.Code)
	}
	checkPaddleCancelGraceArms(t, app, se)
	// subscription.updated reporting canceled (not past_due): grace
	// ends at the paid period end, with no offline dunning extension.
	provisionForEvents(t, app, se, "sub_guard_002")
	if rec := sendPaddleEvent(t, se, subEventBody("subscription.updated", "evt_guard_updcx", "sub_guard_002", "canceled")); rec.Code != http.StatusOK {
		t.Fatalf("updated/canceled: %d %s", rec.Code, rec.Body.String())
	}
	subRec, _ := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_guard_002")
	if subRec.GetString("status") != "grace_period" ||
		!subRec.GetDateTime("grace_until").Time().Equal(subRec.GetDateTime("expires_at").Time()) {
		t.Errorf("updated/canceled = status %q grace %v expires %v, want grace_period ending at expiry",
			subRec.GetString("status"), subRec.GetDateTime("grace_until").Time(), subRec.GetDateTime("expires_at").Time())
	}
	// subscription.payment_refunded for an unknown subscription acks.
	if rec := sendPaddleEvent(t, se, subEventBody("subscription.payment_refunded", "evt_guard_srf", "sub_ghost_002", "active")); rec.Code != http.StatusOK {
		t.Errorf("payment_refunded unknown: got %d, want 200 ack", rec.Code)
	}
	if err := paddleUpdate(app, paddleEvent{Data: json.RawMessage(`"x"`)}); err == nil {
		t.Error("paddleUpdate with undecodable payload must error")
	}
	// Refund transaction with no subscription_id acknowledges and
	// downgrades nothing.
	body = `{"event_id":"evt_guard_rf","event_type":"transaction.refunded","data":{"id":"txn_guard_rf","status":"refunded","custom_data":{"email":"lc@example.com"},"totals":{"grand_total":999}}}`
	if rec := sendPaddleEvent(t, se, body); rec.Code != http.StatusOK {
		t.Errorf("refund without subscription: got %d, want 200 ack", rec.Code)
	}
}

// checkPaddleCancelGraceArms pins cancel/grace monotonicity and
// terminal-record guards for sub_guard_001.
func checkPaddleCancelGraceArms(t *testing.T, app *tests.TestApp, se *core.ServeEvent) {
	t.Helper()
	// Canceled with only a billing-period end: grace runs to that end.
	ends := time.Now().UTC().AddDate(0, 2, 0).Truncate(time.Second)
	body := fmt.Sprintf(`{"event_id":"evt_guard_can","event_type":"subscription.canceled","data":{"id":"sub_guard_001","status":"canceled","current_billing_period":{"starts_at":%q,"ends_at":%q},"items":[{"price":{"id":"pri_test_pro"}}]}}`,
		time.Now().UTC().Format(time.RFC3339), ends.Format(time.RFC3339))
	if rec := sendPaddleEvent(t, se, body); rec.Code != http.StatusOK {
		t.Fatalf("cancel with period end: %d %s", rec.Code, rec.Body.String())
	}
	subRec, _ := app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_guard_001")
	if got := subRec.GetDateTime("grace_until").Time(); !got.Equal(ends) {
		t.Errorf("grace_until = %v, want period end %v", got, ends)
	}
	// Monotonic: an admin-shortened grace_until survives a later
	// downgrade event that would otherwise extend it.
	short := time.Now().UTC().AddDate(0, 0, 7).Truncate(time.Second)
	subRec.Set("grace_until", short.Format(time.RFC3339))
	if err := app.Save(subRec); err != nil {
		t.Fatalf("shorten grace: %v", err)
	}
	if rec := sendPaddleEvent(t, se, subEventBody("subscription.canceled", "evt_guard_can2", "sub_guard_001", "canceled")); rec.Code != http.StatusOK {
		t.Fatalf("second cancel: %d", rec.Code)
	}
	subRec, _ = app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_guard_001")
	if got := subRec.GetDateTime("grace_until").Time(); !got.Equal(short) {
		t.Errorf("downgrade extended shortened grace_until: %v -> %v", short, got)
	}
	// Terminal record: a late cancel must not resurrect it as grace.
	subRec.Set("status", "revoked")
	if err := app.Save(subRec); err != nil {
		t.Fatalf("revoke: %v", err)
	}
	if rec := sendPaddleEvent(t, se, subEventBody("subscription.canceled", "evt_guard_can3", "sub_guard_001", "canceled")); rec.Code != http.StatusOK {
		t.Fatalf("cancel on revoked: %d", rec.Code)
	}
	subRec, _ = app.FindFirstRecordByData("subscriptions", "paddle_sub_id", "sub_guard_001")
	if subRec.GetString("status") != "revoked" {
		t.Errorf("terminal subscription resurrected to %q", subRec.GetString("status"))
	}
	// Resume for an unknown subscription acknowledges.
	if rec := sendPaddleEvent(t, se, subEventBody("subscription.resumed", "evt_guard_res", "sub_ghost_001", "active")); rec.Code != http.StatusOK {
		t.Errorf("resume unknown: got %d, want 200 ack", rec.Code)
	}
}

func TestMustParseTimeAndParseAllowedTypes(t *testing.T) {
	want := time.Date(2027, 3, 4, 5, 6, 7, 0, time.UTC)
	if got := mustParseTime(want.Format(time.RFC3339)); !got.Equal(want) {
		t.Errorf("mustParseTime(valid) = %v, want %v", got, want)
	}
	if got := mustParseTime("garbage"); got.Before(time.Now().Add(-time.Minute)) || got.After(time.Now().Add(time.Minute)) {
		t.Errorf("mustParseTime(garbage) = %v, want ~now fallback", got)
	}
	if got := parseAllowedTypes(""); len(got) != 0 {
		t.Errorf("parseAllowedTypes(empty) = %v, want []", got)
	}
	if got := parseAllowedTypes("{broken"); len(got) != 0 {
		t.Errorf("parseAllowedTypes(broken) = %v, want [] (never partial trust)", got)
	}
	if got := parseAllowedTypes(`["kds","admin"]`); len(got) != 2 || got[0] != "kds" {
		t.Errorf("parseAllowedTypes(valid) = %v", got)
	}
}

// Misconfigured deployment (collections missing) must fail closed with
// an error Paddle retries on, never mint a partial entitlement.
func TestPaddleProvisionMissingCollectionsFailClosed(t *testing.T) {
	setPaddleEnv(t)
	restore := stubReceiptEmail(t, new(string))
	defer restore()
	ev := paddleEvent{EventID: "evt_misconf", EventType: "subscription.created",
		Data: json.RawMessage(`{"id":"sub_misconf","status":"active","custom_data":{"email":"misconf@example.com"},"items":[{"price":{"id":"pri_test_pro"}}]}`)}

	appNoTenants, _ := setupDirectAppWithoutCollection(t, map[string]bool{"tenants": true})
	defer appNoTenants.Cleanup()
	if err := paddleProvision(appNoTenants, ev, true); err == nil {
		t.Error("missing tenants collection: provision succeeded, want fail-closed error")
	}
	if _, err := upsertTenantByEmail(appNoTenants, "misconf@example.com", "", "paddle"); err == nil {
		t.Error("missing tenants collection: upsert succeeded, want error")
	}
}
