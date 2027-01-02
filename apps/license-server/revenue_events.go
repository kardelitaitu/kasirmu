package main

// Revenue event persistence (revenue-data-pipeline-plan.md, Phase A).
//
// saveRevenueEvent records a completed payment from either provider into
// the revenue_events collection so the admin dashboard can show REAL
// transaction revenue (not the price-map estimate):
//
//	Paddle   → event_id = Paddle event_id,  currency = USD
//	Midtrans → event_id = Midtrans transaction_id, currency = IDR
//
// Both the native amount and its FX-converted counterpart are stored, so
// the stats endpoint can sum in either currency without re-fetching the
// rate per record. The event_id is the dedup key: webhook retries (Paddle
// retries non-2xx; Midtrans may resend) are idempotent.

import (
	"fmt"
	"log"
	"strconv"
	"strings"

	"github.com/pocketbase/pocketbase/core"
)

// revenueEvent is the data needed to persist one payment record.
type revenueEvent struct {
	Provider string // "paddle" | "midtrans"
	EventID  string // provider event/transaction id (dedup key)
	TenantID string // tenants record id
	TierKey  string // plus/pro/premium/enterprise ("" if unknown)
	// NativeAmountMinor carries the amount as an integer in the native
	// currency's minor units — USD cents for Paddle, whole rupiah for
	// Midtrans (IDR pricing never uses sen, and the stored amount_idr is
	// already whole rupiah). LSE-7: monetary values stay i64 end-to-end;
	// float64 appears only inside the FX conversion and the amount_usd
	// display field.
	NativeAmountMinor int64
	NativeCurrency    string // "USD" | "IDR"
	SubscriptionID    string // paddle_sub_id or midtrans_sub_id (optional)
	Notes             string // metadata (payment_type, bundle, etc.)
}

// maxRevenueAmountMinor is the house ingest ceiling for a booked
// amount, mirroring foundation::money::MAX_MINOR_UNITS in the Rust
// workspace: no ledger row may carry more minor units than this,
// whatever a signed gateway webhook echoes.
const maxRevenueAmountMinor int64 = 1_000_000_000_000

// requireBoundedRevenueAmount refuses a webhook amount outside
// 1..=maxRevenueAmountMinor before it books (and before it consumes
// the event_id dedup key, so a corrected redelivery can still land).
func requireBoundedRevenueAmount(amount int64) error {
	if amount <= 0 || amount > maxRevenueAmountMinor {
		return fmt.Errorf("revenue amount %d is outside 1..=%d minor units", amount, maxRevenueAmountMinor)
	}
	return nil
}

// revenueAlreadyRecorded is the shared idempotency probe for both
// revenue ledgers: true when the collection already holds a row for
// eventID (a webhook retry). A lookup failure other than "no rows"
// is logged and reported as not-recorded -- the insert proceeds and
// the unique index rejects a true duplicate, so a transient read
// failure cannot silently drop a payment or a refund.
func revenueAlreadyRecorded(app core.App, collection, eventID string) bool {
	existing, err := app.FindFirstRecordByData(collection, "event_id", eventID)
	if err == nil && existing != nil {
		return true
	}
	if err != nil && !isNoRowsError(err) {
		log.Printf("%s: lookup failed for event=%s: %v", collection, eventID, err)
	}
	return false
}

// normalizeRevenueAmounts converts a native minor-unit amount into
// both stored currencies. Midtrans gross_amount is an integer
// string in IDR; Paddle totals are decimal in USD. The native
// amount arrives in minor units (LSE-7): USD cents, IDR whole
// rupiah. An unrecognised currency normalizes to zeroes, as both
// callers always have.
func normalizeRevenueAmounts(nativeMinor int64, nativeCurrency string) (amountUsd, amountIdr float64) {
	switch strings.ToUpper(nativeCurrency) {
	case "USD":
		amountUsd = float64(nativeMinor) / 100.0
		fx, _, _ := getFxRate()
		amountIdr = amountUsd * fx
	case "IDR":
		amountIdr = float64(nativeMinor)
		fx, _, _ := getFxRate()
		if fx > 0 {
			amountUsd = amountIdr / fx
		}
	}
	return amountUsd, amountIdr
}

// setRevenueFieldIfPresent writes an optional ledger field only
// when the provider supplied it, keeping absent fields absent
// rather than storing empty strings.
func setRevenueFieldIfPresent(rec *core.Record, field, value string) {
	if value != "" {
		rec.Set(field, value)
	}
}

// saveRevenueEvent persists a completed payment idempotently. Returns
// (saved bool, err) — saved=false when the event_id already exists.
func saveRevenueEvent(app core.App, ev revenueEvent) (bool, error) {
	if ev.EventID == "" {
		return false, nil
	}
	if err := requireBoundedRevenueAmount(ev.NativeAmountMinor); err != nil {
		return false, err
	}
	// Only USD/IDR have a defined minor-unit/FX meaning here. An
	// unknown (or blank) currency used to fall through the switch
	// below and book a zero-amount row, consuming the event_id
	// dedup key so a corrected redelivery could never land.
	ev.NativeCurrency = strings.ToUpper(strings.TrimSpace(ev.NativeCurrency))
	if ev.NativeCurrency != "USD" && ev.NativeCurrency != "IDR" {
		return false, fmt.Errorf("revenue currency %q is not USD or IDR", ev.NativeCurrency)
	}

	// Idempotency: skip if the event is already recorded (webhook retry).
	if revenueAlreadyRecorded(app, "revenue_events", ev.EventID) {
		return false, nil
	}

	amountUsd, amountIdr := normalizeRevenueAmounts(ev.NativeAmountMinor, ev.NativeCurrency)

	coll, err := app.FindCollectionByNameOrId("revenue_events")
	if err != nil {
		return false, err
	}
	rec := core.NewRecord(coll)
	rec.Set("event_id", ev.EventID)
	rec.Set("provider", ev.Provider)
	rec.Set("tenant_id", ev.TenantID)
	rec.Set("currency", ev.NativeCurrency)
	rec.Set("amount_usd", round2(amountUsd))
	rec.Set("amount_idr", int64(amountIdr))
	setRevenueFieldIfPresent(rec, "tier_key", ev.TierKey)
	setRevenueFieldIfPresent(rec, "subscription_id", ev.SubscriptionID)
	setRevenueFieldIfPresent(rec, "notes", ev.Notes)
	if err := app.Save(rec); err != nil {
		return false, err
	}
	log.Printf("revenue_events: recorded %s event=%s amount=%d %s (minor units)",
		ev.Provider, ev.EventID, ev.NativeAmountMinor, ev.NativeCurrency)
	return true, nil
}

// parseMidtransGrossAmountMinor converts a Midtrans gross_amount string
// (IDR with two decimals, e.g. "199000" or "199000.00") to an int64 in
// whole rupiah (LSE-7 minor units; IDR pricing never uses sen). The
// shape must be canonical -- digits with an optional one- or
// two-digit sen fraction, the same grammar normalizeMidtransAmount
// recognises. Anything else (sign, scientific or hex float, Inf/NaN,
// sub-sen precision, a value beyond int64) returns 0, the refusal
// sentinel callers already treat as "do not book":: strconv.ParseFloat would happily reinterpret those
// shapes, and a negative refunds[] entry would offset the
// API-confirmed clawback total instead of refusing.
func parseMidtransGrossAmountMinor(gross string) int64 {
	g := strings.TrimSpace(gross)
	if g == "" {
		return 0
	}
	intPart, fracPart, hasFrac := strings.Cut(g, ".")
	if intPart == "" || strings.IndexFunc(intPart, func(r rune) bool { return r < '0' || r > '9' }) >= 0 ||
		(hasFrac && (len(fracPart) > 2 || fracPart == "" ||
			strings.IndexFunc(fracPart, func(r rune) bool { return r < '0' || r > '9' }) >= 0)) {
		log.Printf("midtrans: unparseable gross_amount=%q", gross)
		return 0
	}
	whole, err := strconv.ParseInt(intPart, 10, 64)
	if err != nil {
		log.Printf("midtrans: unparseable gross_amount=%q", gross)
		return 0
	}
	// Sen fraction, rounded half-up to the nearest whole rupiah.
	sen := int64(0)
	if hasFrac {
		sen, _ = strconv.ParseInt(fracPart, 10, 64)
		if len(fracPart) == 1 {
			sen *= 10
		}
	}
	if sen >= 50 {
		if whole == int64(^uint64(0)>>1) {
			log.Printf("midtrans: unparseable gross_amount=%q", gross)
			return 0
		}
		whole++
	}
	return whole
}

// round2 rounds to 2 decimal places for money values.
func round2(v float64) float64 {
	return float64(int64(v*100+0.5)) / 100
}

// isNoRowsError reports whether a PocketBase query error means "no match"
// (which we treat as a fresh event, not a failure).
func isNoRowsError(err error) bool {
	if err == nil {
		return false
	}
	msg := err.Error()
	return strings.Contains(msg, "no rows") ||
		strings.Contains(msg, "not found") ||
		strings.Contains(msg, "sql: no rows")
}
