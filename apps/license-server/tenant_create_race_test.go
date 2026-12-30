package main

// Tenant-create race on the shared webhook/trial upsert path.
//
// upsertTenantByEmail is check-then-insert with no lock on the create
// branch: two concurrent first purchases for the same new email (a
// Paddle and a Midtrans checkout, duplicate webhook deliveries, or a
// trial claim racing a purchase) both miss the email lookup, both
// build a tenant, and the production unique index on tenants(email)
// rejects the loser's Save. The loser returned that Save error, so a
// paid webhook failed provisioning (and a trial claim silently
// dropped its tenant link) even though the tenant now exists. The
// self-signup door (createTenant) already adopts the race winner on
// exactly this Save failure; the upsert must do the same, including
// the phone backfill the existing-tenant branch performs under the
// tenant lock.

import (
	"database/sql"
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

// tenantCreateRaceApp deterministically replays the losing interleaving:
// the first tenants/email lookup reports "absent" (as it did before the
// winner committed) while the winner row is landed underneath, so the
// production insert that follows collides with the unique email index
// exactly as the concurrent loser's did. No timing, no goroutines.
type tenantCreateRaceApp struct {
	core.App
	email    string
	raced    bool
	winnerID string
}

func (a *tenantCreateRaceApp) FindFirstRecordByData(
	collectionModelOrIdentifier any, key string, value any,
) (*core.Record, error) {
	if !a.raced && collectionModelOrIdentifier == "tenants" && key == "email" && value == a.email {
		a.raced = true
		winner, err := createTenant(a.App, a.email, "")
		if err != nil {
			return nil, err
		}
		a.winnerID = winner.Id
		return nil, sql.ErrNoRows
	}
	return a.App.FindFirstRecordByData(collectionModelOrIdentifier, key, value)
}

func TestUpsertTenantByEmail_CreateRaceAdoptsWinner(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	// The Go-built test fixture omits the production unique email
	// index (pb_schema.json carries idx_tenants_email); attach it —
	// the race only exists because that index rejects the second
	// insert, and without it the loser would mint a duplicate tenant
	// instead of erroring.
	col, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection not found: %v", err)
	}
	col.Indexes = append(col.Indexes, "CREATE UNIQUE INDEX idx_tenants_email ON tenants (email)")
	if err := app.Save(col); err != nil {
		t.Fatalf("failed to attach the production email index: %v", err)
	}

	const email = "create-race@example.com"
	race := &tenantCreateRaceApp{App: app, email: email}
	got, err := upsertTenantByEmail(race, email, "+628999", "paddle")
	if err != nil {
		t.Fatalf("create race must adopt the winner, got error: %v", err)
	}
	if !race.raced || race.winnerID == "" {
		t.Fatal("race interleaving was not replayed")
	}
	if got.Id != race.winnerID {
		t.Errorf("tenant id = %s, want race winner %s", got.Id, race.winnerID)
	}
	// The winner was created with the placeholder phone; the loser's
	// checkout phone backfills it, as on the existing-tenant branch.
	if got.GetString("phone") != "+628999" {
		t.Errorf("phone = %q, want +628999 backfilled onto the winner", got.GetString("phone"))
	}
	rows, err := app.FindRecordsByFilter("tenants", "email = {:email}", "", 0, 0,
		map[string]any{"email": email})
	if err != nil {
		t.Fatalf("count tenants: %v", err)
	}
	if len(rows) != 1 {
		t.Errorf("tenants for %s = %d, want exactly 1", email, len(rows))
	}
}
