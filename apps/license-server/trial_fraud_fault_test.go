package main

// Slice B (trial_fraud.go fault paths): the ensure/retain branches the
// happy-path erasure tests never reach. Every fault must surface as an
// error (or, for a genuinely absent collection, a logged skip) and must
// write nothing — a silently swallowed failure here would either expose
// the salted hashes through public API rules or reset the trial lock.
//
// Bug pin: ensureTrialFraudSalt drew its salt from crypto/rand directly,
// bypassing the shared randRead entropy seam (web_otp.go) every other
// token/code minter uses, so a dead entropy source could not be proven
// to fail salt generation closed. It now draws through randRead.

import (
	"errors"
	"strings"
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

// tfFaultApp is a local fault wrapper for the collection-level failures
// sliceMFaultApp cannot inject: its Save only faults *core.Record, so a
// collection save (rules repair, collection creation) passes through.
// tfFaultApp faults trial_fraud_hashes collection saves and can fail
// FindCollectionByNameOrId always or only after N successful lookups
// (the retain path looks the collection up twice).
type tfFaultApp struct {
	core.App
	failCollectionSave      bool
	failFindCollection      bool
	failFindCollectionAfter int // 0 = never; N = fail lookups after the Nth
	findCollectionCalls     int
}

func (a *tfFaultApp) FindCollectionByNameOrId(nameOrId string) (*core.Collection, error) {
	if nameOrId == trialFraudCollection {
		a.findCollectionCalls++
		if a.failFindCollection ||
			(a.failFindCollectionAfter > 0 && a.findCollectionCalls > a.failFindCollectionAfter) {
			return nil, errInjectedFault
		}
	}
	return a.App.FindCollectionByNameOrId(nameOrId)
}

func (a *tfFaultApp) Save(model core.Model) error {
	if a.failCollectionSave {
		if coll, ok := model.(*core.Collection); ok && coll != nil &&
			coll.Name == trialFraudCollection {
			return errInjectedFault
		}
	}
	return a.App.Save(model)
}

func tfSaltRow(t *testing.T, app core.App) *core.Record {
	t.Helper()
	row, err := app.FindFirstRecordByData(trialFraudCollection, "kind", "salt")
	if err != nil {
		t.Fatalf("find salt row: %v", err)
	}
	return row
}

func tfDeleteSalt(t *testing.T, app core.App) {
	t.Helper()
	if err := app.Delete(tfSaltRow(t, app)); err != nil {
		t.Fatalf("delete salt row: %v", err)
	}
}

func tfAssertNoSalt(t *testing.T, app core.App) {
	t.Helper()
	if row, err := app.FindFirstRecordByData(trialFraudCollection, "kind", "salt"); err == nil {
		t.Errorf("salt row %s exists after a refused salt generation", row.Id)
	}
}

// tfSetPublicRules reproduces a legacy deployment whose collection was
// created with empty-string (PUBLIC guest) API rules.
func tfSetPublicRules(t *testing.T, app core.App) {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	public := ""
	coll.ListRule = &public
	coll.ViewRule = &public
	coll.CreateRule = &public
	coll.UpdateRule = &public
	coll.DeleteRule = &public
	if err := app.Save(coll); err != nil {
		t.Fatalf("save public rules: %v", err)
	}
}

// An existing collection with public rules is repaired to superuser-only
// (nil) on ensure, and the existing salt — which every retained hash is
// keyed by — is preserved, not rotated.
func TestTrialFraudFault_EnsureRepairsPublicRulesAndPreservesSalt(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	salt := tfSaltRow(t, app).GetString("hash")
	if salt == "" {
		t.Fatal("seeded salt row has an empty hash")
	}
	tfSetPublicRules(t, app)

	if err := ensureTrialFraudHashes(app); err != nil {
		t.Fatalf("ensureTrialFraudHashes: %v", err)
	}
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("refetch collection: %v", err)
	}
	if coll.ListRule != nil || coll.ViewRule != nil || coll.CreateRule != nil ||
		coll.UpdateRule != nil || coll.DeleteRule != nil {
		t.Errorf("rules not repaired to nil: list=%v view=%v create=%v update=%v delete=%v",
			coll.ListRule, coll.ViewRule, coll.CreateRule, coll.UpdateRule, coll.DeleteRule)
	}
	if got := tfSaltRow(t, app).GetString("hash"); got != salt {
		t.Errorf("salt changed across rules repair: got %q, want preserved %q", got, salt)
	}
}

// If the rules-repair save fails, ensure must refuse rather than boot
// with the hashes (and salt) publicly readable.
func TestTrialFraudFault_EnsureRulesRepairSaveFailure(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfSetPublicRules(t, app)

	faulty := &tfFaultApp{App: app, failCollectionSave: true}
	err := ensureTrialFraudHashes(faulty)
	if !errors.Is(err, errInjectedFault) ||
		!strings.Contains(err.Error(), "failed to normalize") {
		t.Fatalf("ensure with a failing rules-repair save = %v, want the wrapped fault", err)
	}
	coll, findErr := app.FindCollectionByNameOrId(trialFraudCollection)
	if findErr != nil {
		t.Fatalf("refetch collection: %v", findErr)
	}
	if coll.ListRule == nil {
		t.Error("rules were repaired despite the refused save")
	}
}

// A deployment without the collection whose creation save fails gets the
// wrapped creation error, not a half-provisioned boot.
func TestTrialFraudFault_EnsureCreateCollectionSaveFailure(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	salt := tfSaltRow(t, app).GetString("hash")

	// Hide the existing collection so ensure takes the create path, then
	// fault the creation save.
	faulty := &tfFaultApp{App: app, failFindCollection: true, failCollectionSave: true}
	err := ensureTrialFraudHashes(faulty)
	if !errors.Is(err, errInjectedFault) ||
		!strings.Contains(err.Error(), "failed to create "+trialFraudCollection+" collection") {
		t.Fatalf("ensure with a failing create save = %v, want the wrapped fault", err)
	}
	if got := tfSaltRow(t, app).GetString("hash"); got != salt {
		t.Errorf("existing salt disturbed by the refused create: got %q, want %q", got, salt)
	}
}

// Salt generation without its collection is a wrapped lookup error.
func TestTrialFraudFault_SaltCollectionNotFound(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()

	faulty := &sliceMFaultApp{
		App:            app,
		failQuery:      trialFraudCollection,
		failCollection: trialFraudCollection,
	}
	err := ensureTrialFraudSalt(faulty)
	if !errors.Is(err, errInjectedFault) ||
		!strings.Contains(err.Error(), trialFraudCollection+" collection not found") {
		t.Fatalf("ensureTrialFraudSalt without its collection = %v, want the wrapped fault", err)
	}
}

// A dead entropy source must fail salt generation closed and leave no
// salt row behind (the randRead seam pin: this test fails against the
// old direct crypto/rand draw, which would happily mint a salt).
func TestTrialFraudFault_SaltRandFailure(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfDeleteSalt(t, app)
	stubRandRead(t, func([]byte) (int, error) { return 0, errRandDown })

	err := ensureTrialFraudSalt(app)
	if !errors.Is(err, errRandDown) ||
		!strings.Contains(err.Error(), "generating trial fraud salt") {
		t.Fatalf("ensureTrialFraudSalt with a dead CSPRNG = %v, want the wrapped failure", err)
	}
	tfAssertNoSalt(t, app)
}

// A failed salt save surfaces wrapped and persists nothing.
func TestTrialFraudFault_SaltSaveFailure(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfDeleteSalt(t, app)

	faulty := &sliceMFaultApp{App: app, failSave: trialFraudCollection}
	err := ensureTrialFraudSalt(faulty)
	if !errors.Is(err, errInjectedFault) ||
		!strings.Contains(err.Error(), "saving trial fraud salt") {
		t.Fatalf("ensureTrialFraudSalt with a failing save = %v, want the wrapped fault", err)
	}
	tfAssertNoSalt(t, app)
}

// Retention against a deployment where the collection was never
// provisioned is a logged skip, not an erasure failure.
func TestTrialFraudFault_RetainCollectionAbsentSkips(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("drop collection: %v", err)
	}

	retained, err := retainTrialFraudHashes(app, "gone@test.com", []string{"111111111111111"})
	if err != nil || retained != 0 {
		t.Fatalf("retain without the collection = (%d, %v), want (0, nil) skip", retained, err)
	}
}

// A collection lookup failure that is not "absent" aborts retention:
// treating it as absent would silently drop the trial lock.
func TestTrialFraudFault_RetainLookupFailure(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()

	faulty := &sliceMFaultApp{App: app, failCollection: trialFraudCollection}
	retained, err := retainTrialFraudHashes(faulty, "gone@test.com", []string{"111111111111111"})
	if retained != 0 || !errors.Is(err, errInjectedFault) ||
		!strings.Contains(err.Error(), "looking up "+trialFraudCollection+" collection") {
		t.Fatalf("retain with a failing lookup = (%d, %v), want (0, wrapped fault)", retained, err)
	}
}

// If the salt cannot be (re)created during retention, the error
// propagates and no hash is retained under a missing key.
func TestTrialFraudFault_RetainEnsureSaltFailure(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfDeleteSalt(t, app)

	faulty := &sliceMFaultApp{App: app, failSave: trialFraudCollection}
	retained, err := retainTrialFraudHashes(faulty, "gone@test.com", []string{"111111111111111"})
	if retained != 0 || !errors.Is(err, errInjectedFault) ||
		!strings.Contains(err.Error(), "saving trial fraud salt") {
		t.Fatalf("retain with a failing salt save = (%d, %v), want (0, wrapped fault)", retained, err)
	}
	tfAssertNoSalt(t, app)
}

// The collection re-lookup after the existence check can still fail;
// retention must abort rather than retain under a guessed collection.
func TestTrialFraudFault_RetainCollectionRelookupFailure(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()

	// Baseline: a healthy retain records email+device+pair, and a repeat
	// retain of the same entries adds nothing (already-retained skip).
	if retained, err := retainTrialFraudHashes(app, "gone@test.com", []string{"111111111111111"}); err != nil || retained != 3 {
		t.Fatalf("healthy retain = (%d, %v), want (3, nil)", retained, err)
	}
	if retained, err := retainTrialFraudHashes(app, "gone@test.com", []string{"111111111111111"}); err != nil || retained != 0 {
		t.Fatalf("repeat retain = (%d, %v), want (0, nil)", retained, err)
	}

	// First lookup (existence check) succeeds; the salt row is present so
	// ensureTrialFraudSalt needs no lookup; the re-lookup then fails.
	faulty := &tfFaultApp{App: app, failFindCollectionAfter: 1}
	retained, err := retainTrialFraudHashes(faulty, "other@test.com", []string{"222222222222222"})
	if retained != 0 || !errors.Is(err, errInjectedFault) {
		t.Fatalf("retain with a failing re-lookup = (%d, %v), want (0, injected fault)", retained, err)
	}
	if faulty.findCollectionCalls != 2 {
		t.Errorf("collection lookups = %d, want 2 (existence check + re-lookup)",
			faulty.findCollectionCalls)
	}
	rows, findErr := app.FindRecordsByFilter(trialFraudCollection,
		"kind != {:salt}", "", 0, 0, map[string]any{"salt": "salt"})
	if findErr != nil {
		t.Fatalf("find retained rows: %v", findErr)
	}
	if len(rows) != 3 {
		t.Errorf("retained rows = %d, want the 3 baseline rows and nothing from the refused re-lookup", len(rows))
	}
}

// A salt row whose hash was blanked (raw write bypassing the field
// pattern) satisfies ensureTrialFraudSalt's existence check but yields
// no key: retention must refuse instead of hashing under an empty salt
// anyone could reproduce.
func TestTrialFraudFault_RetainEmptySaltRefused(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	salt := tfSaltRow(t, app)
	sliceMRaw(t, app,
		"UPDATE "+trialFraudCollection+" SET hash = '' WHERE id = {:id}",
		map[string]any{"id": salt.Id})

	retained, err := retainTrialFraudHashes(app, "gone@test.com", []string{"111111111111111"})
	if retained != 0 || err == nil ||
		!strings.Contains(err.Error(), "trial fraud salt unavailable") {
		t.Fatalf("retain with an empty salt = (%d, %v), want (0, salt unavailable)", retained, err)
	}
	rows, findErr := app.FindRecordsByFilter(trialFraudCollection,
		"kind != {:salt}", "", 0, 0, map[string]any{"salt": "salt"})
	if findErr != nil {
		t.Fatalf("find retained rows: %v", findErr)
	}
	if len(rows) != 0 {
		t.Errorf("retained %d rows under an empty salt", len(rows))
	}
}
