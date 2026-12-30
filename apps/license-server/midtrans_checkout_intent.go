package main

// Midtrans checkout-intent records (G4#2, owner ruling 2026-12-25,
// option C — landed before the first charge).
//
// The Snap checkout endpoint persists WHAT a checkout is for — tier,
// period, bundle, exact gross_amount, and tenant, keyed by order_id —
// BEFORE calling Snap. The payment-notification webhook then resolves
// the licence from this record: the intent is the tier's identity, and
// the settled amount is only verified exact against it.
//
// Why: amount-as-identity (the old MIDTRANS_PRICE_TIERS reverse lookup)
// only works full-price-only. Any discount, promotion, grandfathered
// price, or bundle repricing would need a price-map entry per amount,
// and two tiers sharing an amount would be indistinguishable. With the
// intent persisted server-side at checkout, the amount a buyer paid is
// a check, not a lookup key — the price map now only prices NEW
// checkouts (midtransAmountForTier), it no longer decides what a
// settled charge mints.
//
// No-intent policy (decided here, pinned by tests):
//
//   - A settled charge with no intent that would MINT a new licence
//     fails safe: 500, no licence, explicit log. There is no legacy
//     fallback for minting — this landed before the first charge
//     (ID-only beta, G4#4), so no in-flight Snap order predates it,
//     and resurrecting amount-as-identity for unknown orders would
//     reopen exactly what the ruling closed. The 500 makes Midtrans
//     retry and the operator see the refusal; a genuinely paid order
//     can be honoured by writing its intent row by hand, after which
//     the retry provisions normally.
//   - A settled charge with no intent on a KNOWN subscription (an
//     existing license key / subscription record for its
//     subscription_id, or for its order_id on a re-delivery) is a
//     recurring charge: it never went through Snap checkout, gets a
//     fresh order_id every cycle, and can never carry an intent.
//     Refusing it would break every renewal, so it keeps the legacy
//     amount-map resolution with the custom-field cross-checks
//     (midtransTierForNotification). It can only refresh a licence
//     that already exists — never mint a new one.
//   - The amount map is deliberately NOT a cross-check on intent
//     orders: a discounted or grandfathered intent amount may map to
//     a different tier (or nothing) in today's map, and the buyer
//     must get what checkout sold them. Exact-amount-vs-intent plus
//     the custom-field agreement checks are the stronger gate.

import (
	"fmt"
	"log"
	"strings"

	"github.com/pocketbase/pocketbase/core"
)

// midtransCheckoutIntentCollection records Snap checkout intents.
const midtransCheckoutIntentCollection = "midtrans_checkout_intents"

// Intent lifecycle: pending at checkout, settled once the webhook
// provisions from it. A Snap failure leaves the row pending (the order
// was never payable — the buyer never got a token); orphaned pending
// rows are inert audit, never a provisioning input until a signed
// settlement for that exact order_id arrives.
const (
	midtransIntentPending = "pending"
	midtransIntentSettled = "settled"
)

// ensureMidtransCheckoutIntentsCollection creates the intent collection
// when missing and repairs its rules when it exists.
//
// Programmatic rather than a pb_schema.json entry, following
// ensureTenantIdentitiesCollection: one code path covers a fresh volume
// and an existing one, and the definition cannot drift from the code
// that reads it. Wired into boot in main.go after ensureCollections
// (the tenant relation needs the tenants collection to exist).
func ensureMidtransCheckoutIntentsCollection(app core.App) error {
	existing, err := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection)
	if err == nil {
		// Superuser-only (LSE-5): nil rules; "" would be PUBLIC guest
		// access, and an anonymous write here could forge an intent
		// for any tier at any amount.
		return ensureSuperuserOnlyRules(app, existing)
	}

	tenantsColl, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		return fmt.Errorf("tenants collection not found: %w", err)
	}

	collection := core.NewBaseCollection(midtransCheckoutIntentCollection)
	collection.ListRule = nil
	collection.ViewRule = nil
	collection.CreateRule = nil
	collection.UpdateRule = nil
	collection.DeleteRule = nil

	// order_id is the webhook's lookup key and is unique: one intent
	// per order, a second write must fail rather than overwrite what
	// the first checkout sold.
	collection.Fields.Add(&core.TextField{Name: "order_id", Required: true, Max: 128})
	collection.Fields.Add(&core.RelationField{
		Name:         "tenant_id",
		Required:     true,
		CollectionId: tenantsColl.Id,
		MaxSelect:    1,
	})
	collection.Fields.Add(&core.TextField{Name: "tier_key", Required: true, Max: 32})
	// Plan-period vocabulary (month/year), normalized at checkout —
	// never the website's monthly/yearly.
	collection.Fields.Add(&core.TextField{Name: "period", Required: true, Max: 16})
	collection.Fields.Add(&core.TextField{Name: "bundle_id", Required: false, Max: 64})
	// Exact IDR gross_amount as a normalized integer string. Text, not
	// Number: PocketBase numbers are floats, and money compares exact.
	collection.Fields.Add(&core.TextField{Name: "gross_amount", Required: true, Max: 32})
	collection.Fields.Add(&core.TextField{Name: "status", Required: true, Max: 16})
	// The transaction that settled the intent (audit + replay guard).
	collection.Fields.Add(&core.TextField{Name: "transaction_id", Required: false, Max: 128})
	collection.Fields.Add(&core.AutodateField{Name: "created", OnCreate: true})
	collection.Fields.Add(&core.AutodateField{Name: "updated", OnCreate: true, OnUpdate: true})
	collection.Indexes = append(collection.Indexes,
		"CREATE UNIQUE INDEX idx_midtrans_checkout_intents_order ON midtrans_checkout_intents (order_id)")

	if err := app.Save(collection); err != nil {
		return err
	}
	log.Printf("migrated: created %s collection (G4#2 checkout intents)", midtransCheckoutIntentCollection)
	return nil
}

// midtransCheckoutIntent is the resolved intent a webhook provisions
// from. TenantID is the register-first tenant that started checkout —
// the webhook provisions for that tenant, never for an email a
// notification merely claims.
type midtransCheckoutIntent struct {
	RecordID string
	OrderID  string
	TenantID string
	Tier     string
	Period   string
	Bundle   string
	Amount   string // normalized integer IDR string
	Status   string
	TxnID    string
}

// createMidtransCheckoutIntent persists the intent for a Snap checkout.
// Called BEFORE the Snap API: if this fails the checkout must not
// proceed, because a payable order without an intent is an order the
// webhook will (correctly) refuse to mint from.
func createMidtransCheckoutIntent(app core.App, orderID, tenantID, tier, period, bundle, amount string) error {
	coll, err := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection)
	if err != nil {
		return fmt.Errorf("%s collection not found: %w", midtransCheckoutIntentCollection, err)
	}
	rec := core.NewRecord(coll)
	rec.Set("order_id", orderID)
	rec.Set("tenant_id", tenantID)
	rec.Set("tier_key", tier)
	rec.Set("period", normalizeBillingPeriod(period))
	rec.Set("bundle_id", normalizeBundleID(bundle))
	rec.Set("gross_amount", normalizeMidtransAmount(amount))
	rec.Set("status", midtransIntentPending)
	if err := app.Save(rec); err != nil {
		return fmt.Errorf("failed to persist checkout intent for order %s: %w", orderID, err)
	}
	return nil
}

// findMidtransCheckoutIntent loads the intent for an order_id, or
// (nil, nil) when none exists — absence is a policy decision for the
// caller (see the file header), not an error. The returned intent is
// canonicalized on read (tier/bundle/status case and padding, website
// period vocabulary, Midtrans ".00" amount formatting): checkout writes
// canonical rows, but the documented operator remedy for a genuinely
// paid no-intent order is a hand-written row, and that row must compare
// like with like — a monthly rescue row must not read as an unknown
// period (year-default expiry) or refuse on amount formatting alone.
// Canonicalization never invents values: an unknown tier/period or a
// non-integer amount survives to verifyAgainstNotification, which
// refuses it.
func findMidtransCheckoutIntent(app core.App, orderID string) (*midtransCheckoutIntent, error) {
	if strings.TrimSpace(orderID) == "" {
		return nil, nil
	}
	rec, err := app.FindFirstRecordByData(midtransCheckoutIntentCollection, "order_id", orderID)
	if err != nil {
		// A missing COLLECTION is a deployment error and must not be
		// mistaken for a missing intent (which fails safe per-order);
		// surface it so the webhook 500s with the real cause. The
		// collection is ensured at boot, so this only fires on a
		// broken deployment.
		if _, collErr := app.FindCollectionByNameOrId(midtransCheckoutIntentCollection); collErr != nil {
			return nil, fmt.Errorf("%s collection not found: %w", midtransCheckoutIntentCollection, collErr)
		}
		return nil, nil
	}
	return &midtransCheckoutIntent{
		RecordID: rec.Id,
		OrderID:  rec.GetString("order_id"),
		TenantID: rec.GetString("tenant_id"),
		Tier:     strings.ToLower(strings.TrimSpace(rec.GetString("tier_key"))),
		Period:   normalizeBillingPeriod(rec.GetString("period")),
		Bundle:   strings.ToLower(strings.TrimSpace(rec.GetString("bundle_id"))),
		Amount:   normalizeMidtransAmount(rec.GetString("gross_amount")),
		Status:   strings.ToLower(strings.TrimSpace(rec.GetString("status"))),
		TxnID:    strings.TrimSpace(rec.GetString("transaction_id")),
	}, nil
}

// verifyAgainstNotification checks a settled notification against the
// intent it claims to pay for: exact amount, and every custom field
// the checkout embedded must agree with the intent. Custom fields are
// echoes, never authority — a disagreement means tampering or a
// mis-wired checkout, and either way the charge mints nothing.
// tenantEmail is the intent tenant's email (custom_field2's expected
// value); "" skips the email check when the tenant row is gone (the
// caller then fails on the missing tenant anyway).
func (in *midtransCheckoutIntent) verifyAgainstNotification(n midtransNotification, tenantEmail string) error {
	// The intent itself must be provisionable before it is compared:
	// an unknown tier/period would silently default quotas/expiry
	// downstream (free-ish quotas, a year for any period), and a zero
	// or non-integer amount is not a price anybody sold. Refuse even
	// when the notification echoes the row faithfully.
	amount := normalizeMidtransAmount(in.Amount)
	if amount == "" || strings.IndexFunc(amount, func(r rune) bool { return r < '0' || r > '9' }) >= 0 ||
		!knownTierKey(in.Tier) || !knownBillingPeriod(in.Period) {
		return fmt.Errorf("checkout intent for order %s is not provisionable (tier %q period %q amount %q) — rejecting",
			in.OrderID, in.Tier, in.Period, in.Amount)
	}
	if got := normalizeMidtransAmount(n.GrossAmount); got != amount {
		return fmt.Errorf("gross_amount %q does not match checkout intent amount %q for order %s — rejecting",
			n.GrossAmount, amount, in.OrderID)
	}
	if cf := strings.TrimSpace(n.CustomField1); cf != "" && cf != in.Tier {
		return fmt.Errorf("custom_field1 tier %q disagrees with checkout intent tier %q for order %s — rejecting",
			cf, in.Tier, in.OrderID)
	}
	if cf := strings.TrimSpace(n.CustomField3); cf != "" && normalizeMidtransPeriod(cf) != in.Period {
		return fmt.Errorf("custom_field3 period %q disagrees with checkout intent period %q for order %s — rejecting",
			cf, in.Period, in.OrderID)
	}
	if cf := strings.TrimSpace(n.CustomField4); cf != "" && cf != in.Bundle {
		return fmt.Errorf("custom_field4 bundle %q disagrees with checkout intent bundle %q for order %s — rejecting",
			cf, in.Bundle, in.OrderID)
	}
	if cf := strings.TrimSpace(n.CustomField2); cf != "" && tenantEmail != "" &&
		!strings.EqualFold(cf, tenantEmail) {
		return fmt.Errorf("custom_field2 email %q disagrees with checkout intent tenant %q for order %s — rejecting",
			maskEmail(cf), maskEmail(tenantEmail), in.OrderID)
	}
	// Replay guard: an intent settled by a DIFFERENT transaction must
	// not provision again. The same transaction re-delivered is the
	// normal Midtrans retry and stays idempotent downstream.
	if in.Status == midtransIntentSettled && in.TxnID != "" && in.TxnID != n.TransactionID {
		return fmt.Errorf("checkout intent for order %s already settled by transaction %s — refusing second settlement %s",
			in.OrderID, in.TxnID, n.TransactionID)
	}
	return nil
}

// markMidtransIntentSettled consumes the intent after successful
// provisioning. Best-effort: provisioning already succeeded and is
// idempotent by order/subscription, so a failed stamp is logged, not
// returned — failing the webhook here would make Midtrans retry a
// charge that already minted.
func markMidtransIntentSettled(app core.App, intent *midtransCheckoutIntent, transactionID string) {
	rec, err := app.FindRecordById(midtransCheckoutIntentCollection, intent.RecordID)
	if err != nil {
		log.Printf("midtrans webhook: checkout intent %s for order %s not found to mark settled: %v",
			intent.RecordID, intent.OrderID, err)
		return
	}
	rec.Set("status", midtransIntentSettled)
	rec.Set("transaction_id", transactionID)
	if err := app.Save(rec); err != nil {
		log.Printf("midtrans webhook: failed to mark checkout intent settled for order %s: %v", intent.OrderID, err)
	}
}
