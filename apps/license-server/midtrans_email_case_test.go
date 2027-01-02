package main

// Email identity is case-insensitive everywhere else in this server:
// tenants are stored lowercased (normalizeEmail), the checkout-intent
// cross-check compares custom_field2 with EqualFold, and the Paddle
// and trial callers lowercase before upsertTenantByEmail. The Midtrans
// legacy paths did not: a notification carrying "Buyer@Example.com"
// missed the stored "buyer@example.com" row, so provisioning minted a
// SECOND tenant for the same buyer (splitting licence, devices and
// billing history), revenue capture dropped the settled charge as
// "tenant not found", and refund adjustments recorded no tenant.

import "testing"

func TestMidtransEmailCaseFoldsToStoredTenant(t *testing.T) {
	setMidtransEnv(t)
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	seeded, err := createTenant(app, "buyer@example.com", "")
	if err != nil {
		t.Fatalf("seed tenant: %v", err)
	}

	// Provisioning upsert: mixed case (and padded) is the same buyer,
	// never a second tenant.
	got, err := upsertTenantByEmail(app, " Buyer@Example.com ", "", "midtrans")
	if err != nil {
		t.Fatalf("upsert mixed-case email: %v", err)
	}
	if got.Id != seeded.Id {
		t.Errorf("upsert tenant id = %s, want seeded %s (case split minted a duplicate)", got.Id, seeded.Id)
	}
	if n := countRecords(t, app, "tenants"); n != 1 {
		t.Errorf("tenants = %d, want 1", n)
	}

	// Legacy revenue capture (no checkout intent): the settled charge
	// must book against the stored tenant, not drop as unknown.
	midtransCaptureRevenue(app, midtransNotification{
		TransactionID: "txn_case_rev", OrderID: "OZ-CASE-1", GrossAmount: "149000",
		PaymentType: "qris", CustomField1: "plus", CustomField2: "Buyer@Example.com", CustomField3: "month",
	})
	row, err := app.FindFirstRecordByData("revenue_events", "event_id", "txn_case_rev")
	if err != nil {
		t.Fatalf("revenue row for mixed-case buyer: %v", err)
	}
	if row.GetString("tenant_id") != seeded.Id {
		t.Errorf("revenue tenant_id = %q, want %q", row.GetString("tenant_id"), seeded.Id)
	}

	// Refund adjustment: same fold, tenant attributed.
	midtransCaptureAdjustment(app, midtransNotification{
		TransactionID: "txn_case_adj", TransactionStatus: "refund", GrossAmount: "149000.00",
		PaymentType: "qris", CustomField2: "BUYER@example.com",
	})
	adj, err := app.FindFirstRecordByData("revenue_adjustments", "event_id", midtransAdjustmentEventID("refund", "txn_case_adj"))
	if err != nil {
		t.Fatalf("adjustment row for mixed-case buyer: %v", err)
	}
	if adj.GetString("tenant_id") != seeded.Id {
		t.Errorf("adjustment tenant_id = %q, want %q", adj.GetString("tenant_id"), seeded.Id)
	}
}
