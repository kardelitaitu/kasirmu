package main

// Coverage/refusal tests for the Midtrans Snap checkout + checkout-intent
// files: collection repair and boot failure, intent persistence refusals,
// canonical intent reads (including the hand-written rescue row the
// webhook policy documents), verify/replay refusals, best-effort settle
// stamping, and the handler doors that must refuse before any Snap call
// (unknown session, non-active tenant, unrecordable intent).

import (
	"net/http"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
	"github.com/pocketbase/pocketbase/tools/types"
)

// The intent collection holds what a checkout sold; if a legacy/public
// rule set ever lands on it, boot must repair it to superuser-only (an
// anonymous write could forge an intent for any tier at any amount), and
// boot without the tenants relation target must fail loud, not create a
// half-shaped collection.
func TestMidtransCheckoutIntentEnsure_RepairsPublicRulesAndRefusesWithoutTenants(t *testing.T) {
	bare, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("bare test app: %v", err)
	}
	defer bare.Cleanup()
	if err := ensureMidtransCheckoutIntentsCollection(bare); err == nil ||
		!strings.Contains(err.Error(), "tenants collection not found") {
		t.Fatalf("ensure without tenants = %v, want tenants-not-found refusal", err)
	}

	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection)
	if err != nil {
		t.Fatalf("intent collection missing: %v", err)
	}
	coll.ListRule = types.Pointer("")
	coll.ViewRule = types.Pointer("")
	coll.CreateRule = types.Pointer("")
	coll.UpdateRule = types.Pointer("")
	coll.DeleteRule = types.Pointer("")
	if err := app.Save(coll); err != nil {
		t.Fatalf("seed public rules: %v", err)
	}
	if err := ensureMidtransCheckoutIntentsCollection(app); err != nil {
		t.Fatalf("ensure repair: %v", err)
	}
	assertSuperuserOnlyRules(t, app, midtransCheckoutIntentCollection)
	// Idempotent: a second boot ensure is a no-op success.
	if err := ensureMidtransCheckoutIntentsCollection(app); err != nil {
		t.Fatalf("ensure idempotent: %v", err)
	}
	assertSuperuserOnlyRules(t, app, midtransCheckoutIntentCollection)
}

// A failed collection save at boot must surface as an error (the server
// must not boot believing intents can be recorded when they cannot), and
// removing the fault must let the next ensure create the collection.
func TestMidtransCheckoutIntentEnsure_SaveFailureIsLoud(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection)
	if err != nil {
		t.Fatalf("intent collection missing: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("drop intent collection: %v", err)
	}
	// Occupy the intent table's unique-index name so creating the
	// collection fails at save time.
	dummy := core.NewBaseCollection("go95_dummy")
	dummy.Fields.Add(&core.TextField{Name: "x"})
	dummy.Indexes = append(dummy.Indexes,
		"CREATE UNIQUE INDEX idx_midtrans_checkout_intents_order ON go95_dummy (x)")
	if err := app.Save(dummy); err != nil {
		t.Fatalf("seed index collision: %v", err)
	}
	if err := ensureMidtransCheckoutIntentsCollection(app); err == nil {
		t.Fatal("ensure with a failing collection save must error, not boot silently")
	}
	if err := app.Delete(dummy); err != nil {
		t.Fatalf("drop dummy collection: %v", err)
	}
	if err := ensureMidtransCheckoutIntentsCollection(app); err != nil {
		t.Fatalf("ensure after fault removed: %v", err)
	}
	assertSuperuserOnlyRules(t, app, midtransCheckoutIntentCollection)
}

// Intent persistence normalizes the website vocabulary to the canonical
// plan vocabulary, a duplicate order_id refuses instead of overwriting
// what the first checkout sold, and a missing collection refuses (the
// checkout must not proceed to a payable order with no intent).
func TestCreateMidtransCheckoutIntent_NormalizesAndDuplicateRefuses(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "intentcreate001", "intent-create-key", "active")

	if err := createMidtransCheckoutIntent(app, "OZ-PLUS-CREATE-1", "intentcreate001",
		"plus", "Yearly", " Restaurant_Starter ", "750000.00"); err != nil {
		t.Fatalf("create intent: %v", err)
	}
	rec, err := app.FindFirstRecordByData(midtransCheckoutIntentCollection, "order_id", "OZ-PLUS-CREATE-1")
	if err != nil {
		t.Fatalf("stored intent: %v", err)
	}
	if rec.GetString("period") != "year" || rec.GetString("bundle_id") != "restaurant_starter" ||
		rec.GetString("gross_amount") != "750000" || rec.GetString("status") != midtransIntentPending ||
		rec.GetString("tenant_id") != "intentcreate001" || rec.GetString("tier_key") != "plus" {
		t.Errorf("stored intent = period %q bundle %q amount %q status %q tenant %q tier %q",
			rec.GetString("period"), rec.GetString("bundle_id"), rec.GetString("gross_amount"),
			rec.GetString("status"), rec.GetString("tenant_id"), rec.GetString("tier_key"))
	}

	if err := createMidtransCheckoutIntent(app, "OZ-PLUS-CREATE-1", "intentcreate001",
		"premium", "year", "", "1"); err == nil ||
		!strings.Contains(err.Error(), "failed to persist checkout intent") {
		t.Fatalf("duplicate order intent = %v, want persist refusal", err)
	}
	rec, err = app.FindFirstRecordByData(midtransCheckoutIntentCollection, "order_id", "OZ-PLUS-CREATE-1")
	if err != nil {
		t.Fatalf("stored intent after duplicate: %v", err)
	}
	if rec.GetString("tier_key") != "plus" || rec.GetString("gross_amount") != "750000" {
		t.Errorf("duplicate overwrote intent: tier %q amount %q, want plus/750000",
			rec.GetString("tier_key"), rec.GetString("gross_amount"))
	}

	coll, err := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection)
	if err != nil {
		t.Fatalf("intent collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("drop intent collection: %v", err)
	}
	if err := createMidtransCheckoutIntent(app, "OZ-PLUS-CREATE-2", "intentcreate001",
		"plus", "month", "", "49000"); err == nil ||
		!strings.Contains(err.Error(), "collection not found") {
		t.Fatalf("create without collection = %v, want collection-not-found refusal", err)
	}
}

// Blank order is no intent; a missing collection is a deployment error,
// never mistaken for a missing intent; and a hand-written rescue row
// (the documented operator remedy for a genuinely paid no-intent order)
// reads back canonical — website period vocabulary, padded/cased
// tier/bundle, and Midtrans ".00" amount formatting included — so the
// webhook compares like with like instead of refusing a paid order or
// granting a year for a monthly intent.
func TestFindMidtransCheckoutIntent_BlankMissingAndCanonical(t *testing.T) {
	bare, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("bare test app: %v", err)
	}
	defer bare.Cleanup()
	if intent, err := findMidtransCheckoutIntent(bare, "   "); intent != nil || err != nil {
		t.Fatalf("blank order = (%v, %v), want (nil, nil)", intent, err)
	}
	if intent, err := findMidtransCheckoutIntent(bare, "OZ-PLUS-NOCOLL"); intent != nil || err == nil ||
		!strings.Contains(err.Error(), "collection not found") {
		t.Fatalf("missing collection = (%v, %v), want collection-not-found error", intent, err)
	}

	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	if intent, err := findMidtransCheckoutIntent(app, "OZ-PLUS-ABSENT"); intent != nil || err != nil {
		t.Fatalf("absent intent = (%v, %v), want (nil, nil)", intent, err)
	}
	seedMidtransCheckoutIntent(t, app, "OZ-PLUS-CANON-1", " PLUS ", "Monthly",
		" Restaurant_Starter ", "75000.00", "canon@example.com")
	intent, err := findMidtransCheckoutIntent(app, "OZ-PLUS-CANON-1")
	if err != nil || intent == nil {
		t.Fatalf("find canonical intent: (%v, %v)", intent, err)
	}
	if intent.Tier != "plus" || intent.Period != "month" || intent.Bundle != "restaurant_starter" ||
		intent.Amount != "75000" || intent.Status != midtransIntentPending ||
		intent.OrderID != "OZ-PLUS-CANON-1" || intent.RecordID == "" || intent.TenantID == "" {
		t.Errorf("canonical intent = %+v", intent)
	}
}

// Verify is the mint gate: exact amount (a non-zero fraction is a
// different amount, never truncated into a match), optional custom-field
// echoes, the settled-by-another-transaction replay guard, and an
// intent that names no real tier/period or no positive integer amount
// mints nothing even when the notification echoes it faithfully.
func TestMidtransIntentVerify_RefusalsAndReplayGuard(t *testing.T) {
	baseIntent := midtransCheckoutIntent{
		OrderID: "OZ-PLUS-VERIFY-1", Tier: "plus", Period: "month",
		Bundle: "restaurant_starter", Amount: "75000", Status: midtransIntentPending,
	}
	baseNote := midtransNotification{
		TransactionID: "txn_verify_1", OrderID: "OZ-PLUS-VERIFY-1",
		GrossAmount: "75000.00", CustomField1: "plus",
		CustomField2: "Buyer@Example.com", CustomField3: "monthly",
		CustomField4: "restaurant_starter",
	}
	cases := []struct {
		name   string
		mutate func(*midtransCheckoutIntent, *midtransNotification, *string)
		wantOK bool
	}{
		{"exact echoes", func(*midtransCheckoutIntent, *midtransNotification, *string) {}, true},
		{"echoes absent and tenant email unknown", func(_ *midtransCheckoutIntent, n *midtransNotification, email *string) {
			n.CustomField1, n.CustomField2, n.CustomField3, n.CustomField4 = "", "", "", ""
			*email = ""
		}, true},
		{"fraction amount is a different amount", func(_ *midtransCheckoutIntent, n *midtransNotification, _ *string) {
			n.GrossAmount = "75000.99"
		}, false},
		{"intent amount in Midtrans formatting", func(in *midtransCheckoutIntent, n *midtransNotification, _ *string) {
			in.Amount = "75000.00"
			n.GrossAmount = "75000"
		}, true},
		{"settled by same transaction redelivers", func(in *midtransCheckoutIntent, _ *midtransNotification, _ *string) {
			in.Status, in.TxnID = midtransIntentSettled, "txn_verify_1"
		}, true},
		{"settled without transaction id redelivers", func(in *midtransCheckoutIntent, _ *midtransNotification, _ *string) {
			in.Status, in.TxnID = midtransIntentSettled, ""
		}, true},
		{"settled by another transaction refuses replay", func(in *midtransCheckoutIntent, _ *midtransNotification, _ *string) {
			in.Status, in.TxnID = midtransIntentSettled, "txn_someone_else"
		}, false},
		{"pending with stale transaction id still settles", func(in *midtransCheckoutIntent, _ *midtransNotification, _ *string) {
			in.TxnID = "txn_someone_else"
		}, true},
		{"unknown tier intent mints nothing", func(in *midtransCheckoutIntent, n *midtransNotification, _ *string) {
			in.Tier, n.CustomField1 = "plsu", ""
		}, false},
		{"unknown period intent mints nothing", func(in *midtransCheckoutIntent, n *midtransNotification, _ *string) {
			in.Period, n.CustomField3 = "fortnight", ""
		}, false},
		{"zero amount intent mints nothing", func(in *midtransCheckoutIntent, n *midtransNotification, _ *string) {
			in.Amount, n.GrossAmount = "0.00", "0.00"
		}, false},
		{"junk amount intent mints nothing", func(in *midtransCheckoutIntent, n *midtransNotification, _ *string) {
			in.Amount, n.GrossAmount = "75000junk", "75000junk"
		}, false},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			intent, note, email := baseIntent, baseNote, "buyer@example.com"
			tc.mutate(&intent, &note, &email)
			err := intent.verifyAgainstNotification(note, email)
			if tc.wantOK && err != nil {
				t.Errorf("verify = %v, want nil", err)
			}
			if !tc.wantOK && err == nil {
				t.Error("verify = nil, want refusal")
			}
		})
	}
}

// Marking settled is best-effort after provisioning: a vanished record
// or a failing stamp must not fail (or panic) the webhook, and must
// leave the intent exactly as it was; a valid stamp then settles it.
func TestMarkMidtransIntentSettled_MissingAndSaveFailureAreBestEffort(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()
	seedMidtransCheckoutIntent(t, app, "OZ-PLUS-MARK-1", "plus", "month", "", "49000", "mark@example.com")
	intent, err := findMidtransCheckoutIntent(app, "OZ-PLUS-MARK-1")
	if err != nil || intent == nil {
		t.Fatalf("find intent: (%v, %v)", intent, err)
	}

	markMidtransIntentSettled(app, &midtransCheckoutIntent{
		RecordID: "missingrecord01", OrderID: "OZ-PLUS-MARK-1",
	}, "txn_mark_1")
	// An over-long transaction id fails the field's max-length save.
	markMidtransIntentSettled(app, intent, strings.Repeat("x", 129))
	rec, err := app.FindFirstRecordByData(midtransCheckoutIntentCollection, "order_id", "OZ-PLUS-MARK-1")
	if err != nil {
		t.Fatalf("intent after failed stamps: %v", err)
	}
	if rec.GetString("status") != midtransIntentPending || rec.GetString("transaction_id") != "" {
		t.Errorf("failed stamp mutated intent: status %q txn %q",
			rec.GetString("status"), rec.GetString("transaction_id"))
	}

	markMidtransIntentSettled(app, intent, "txn_mark_1")
	rec, err = app.FindFirstRecordByData(midtransCheckoutIntentCollection, "order_id", "OZ-PLUS-MARK-1")
	if err != nil {
		t.Fatalf("intent after stamp: %v", err)
	}
	if rec.GetString("status") != midtransIntentSettled || rec.GetString("transaction_id") != "txn_mark_1" {
		t.Errorf("stamped intent: status %q txn %q", rec.GetString("status"), rec.GetString("transaction_id"))
	}
}

// Only the published amount is ever charged: a price map carrying a
// stale amount beside the published one still charges the published
// amount, and a map carrying only the stale amount refuses.
func TestMidtransAmountForTier_PublishedAmountWinsOverStale(t *testing.T) {
	t.Setenv("MIDTRANS_PRICE_TIERS", "500000:plus:year,490000:plus:year")
	if amt, ok := midtransAmountForTier("plus", "yearly", ""); !ok || amt != "490000" {
		t.Errorf("stale+published map = (%q, %v), want (490000, true)", amt, ok)
	}
	t.Setenv("MIDTRANS_PRICE_TIERS", "500000:plus:year")
	if amt, ok := midtransAmountForTier("plus", "year", ""); ok {
		t.Errorf("stale-only map = (%q, true), want refusal", amt)
	}
}

// Handler doors that refuse before Snap: an unknown session token is
// 401 with nothing recorded, and when the intent cannot be recorded
// the checkout is 500 and Snap is never called (no payable order the
// webhook would have to refuse). Tier/period spelling from the website
// is normalized before pricing.
func TestMidtransSnapHandler_UnknownSessionAndIntentFailureRefuse(t *testing.T) {
	resetRateLimiters()
	setMidtransEnv(t)
	t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year")
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	seedTenant(t, app, "snapintentfail1", "snap-intent-fail-key", "active")
	token := "snap-intent-fail-session"
	webOtpStore.createSession(hashWebToken(token), "snapintentfail1")

	snapCalls := 0
	orig := createMidtransSnap
	createMidtransSnap = func(charge midtransSnapCharge) (midtransSnapResult, error) {
		snapCalls++
		return midtransSnapResult{Token: "snap-tok"}, nil
	}
	defer func() { createMidtransSnap = orig }()

	if rec := servePost(t, se, midtransSnapPath, "Bearer no-such-session", nil,
		`{"tier_key":"plus","period":"month"}`); rec.Code != http.StatusUnauthorized {
		t.Errorf("unknown session: got %d, want 401", rec.Code)
	}
	if snapCalls != 0 {
		t.Fatalf("unknown session reached Snap %d time(s)", snapCalls)
	}
	if n := countRecords(t, app, midtransCheckoutIntentCollection); n != 0 {
		t.Fatalf("unknown session recorded %d intents, want 0", n)
	}

	// Website spelling normalizes: padded/upper tier, monthly period.
	rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil,
		`{"tier_key":" PLUS ","period":" Monthly "}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("normalized checkout: got %d (%s), want 200", rec.Code, rec.Body.String())
	}
	if snapCalls != 1 {
		t.Fatalf("normalized checkout Snap calls = %d, want 1", snapCalls)
	}

	coll, err := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection)
	if err != nil {
		t.Fatalf("intent collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("drop intent collection: %v", err)
	}
	rec = servePost(t, se, midtransSnapPath, "Bearer "+token, nil,
		`{"tier_key":"plus","period":"month"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Errorf("unrecordable intent: got %d (%s), want 500", rec.Code, rec.Body.String())
	}
	if snapCalls != 1 {
		t.Errorf("unrecordable intent reached Snap: calls = %d, want still 1", snapCalls)
	}
}

// A tenant suspended/revoked after its session was issued must not be
// able to start a paid checkout with the still-live session: every
// other session door rechecks tenant status, and taking money for a
// licence the account cannot activate (or was revoked for cause) is
// the failure this refuses. Uniform 401, no intent, no Snap call.
func TestMidtransSnapHandler_SuspendedOrRevokedTenantRefused(t *testing.T) {
	resetRateLimiters()
	setMidtransEnv(t)
	t.Setenv("MIDTRANS_PRICE_TIERS", "49000:plus:month,490000:plus:year")
	app, se := setupDirectApp(t)
	defer app.Cleanup()

	snapCalls := 0
	orig := createMidtransSnap
	createMidtransSnap = func(charge midtransSnapCharge) (midtransSnapResult, error) {
		snapCalls++
		return midtransSnapResult{Token: "snap-tok"}, nil
	}
	defer func() { createMidtransSnap = orig }()

	for _, tc := range []struct{ id, status string }{
		{"snapsuspended01", "suspended"},
		{"snaprevoked0001", "revoked"},
	} {
		seedTenant(t, app, tc.id, "snap-"+tc.status+"-key", tc.status)
		token := "snap-" + tc.status + "-session"
		webOtpStore.createSession(hashWebToken(token), tc.id)
		rec := servePost(t, se, midtransSnapPath, "Bearer "+token, nil,
			`{"tier_key":"plus","period":"month"}`)
		if rec.Code != http.StatusUnauthorized {
			t.Errorf("%s tenant checkout: got %d (%s), want 401", tc.status, rec.Code, rec.Body.String())
		}
	}
	if snapCalls != 0 {
		t.Errorf("non-active tenant reached Snap %d time(s)", snapCalls)
	}
	if n := countRecords(t, app, midtransCheckoutIntentCollection); n != 0 {
		t.Errorf("non-active tenant recorded %d intents, want 0", n)
	}
}
