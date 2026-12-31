package main

// Slice B (trial_fraud block-check fail-open): trialFraudBlocked used to
// conflate "collection absent", "salt absent", and "database error" into
// a silent allow, and an entry-lookup error read as "no match". These
// tests pin the split disposition:
//
//   - database errors (collection lookup, salt read, retained-row count,
//     entry lookup) fail closed: the check returns an error, /trial
//     answers a generic 500 and registers nothing, and activation
//     answers its generic 500 and mints nothing;
//   - a genuinely absent collection or salt degrades to allow (the
//     documented anti-brick posture) but only with a loud WARNING that
//     distinguishes unprovisioned from orphaned retained rows, and
//     never logs email, device, or hash values;
//   - a retained match still blocks, and retention without its
//     collection still skips (erasure is a privacy right) with a
//     WARNING naming how many entries were lost.

import (
	"errors"
	"net/http"
	"strings"
	"testing"

	"github.com/pocketbase/dbx"
	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// tfAssertLogClean fails when any secret (email, device, hash) appears
// in a captured log.
func tfAssertLogClean(t *testing.T, out string, secrets ...string) {
	t.Helper()
	for _, secret := range secrets {
		if secret != "" && strings.Contains(out, secret) {
			t.Errorf("log leaks %q: %q", secret, out)
		}
	}
}

// tfRetainedHashes returns the stored hash values (salt excluded) so
// tests can prove none of them reach the logs.
func tfRetainedHashes(t *testing.T, app core.App) []string {
	t.Helper()
	rows, err := app.FindRecordsByFilter(trialFraudCollection,
		"kind != {:kind}", "", 0, 0, map[string]any{"kind": "salt"})
	if err != nil {
		t.Fatalf("find retained rows: %v", err)
	}
	hashes := make([]string, 0, len(rows))
	for _, row := range rows {
		hashes = append(hashes, row.GetString("hash"))
	}
	return hashes
}

// tfNoRowsApp injects sql no-rows answers for the salt read and/or the
// retained-row count, which a real PocketBase list query never returns
// (it returns an empty slice) but the disposition must still classify
// as "absent", not as a database failure.
type tfNoRowsApp struct {
	core.App
	failSaltNoRows     bool
	failRetainedNoRows bool
}

func (a *tfNoRowsApp) FindRecordsByFilter(
	collectionModelOrIdentifier any, filter, sort string, limit, offset int,
	params ...dbx.Params,
) ([]*core.Record, error) {
	if collectionName(collectionModelOrIdentifier) == trialFraudCollection {
		if a.failSaltNoRows && filter == "kind = {:kind}" {
			return nil, errors.New("sql: no rows in result set")
		}
		if a.failRetainedNoRows && filter == "kind != {:kind}" {
			return nil, errors.New("sql: no rows in result set")
		}
	}
	return a.App.FindRecordsByFilter(collectionModelOrIdentifier, filter, sort, limit, offset, params...)
}

// A database error reading the salt must fail closed at every door:
// the check returns the wrapped error, /trial answers a generic 500
// (no internal detail) and registers no claim, and trial activation
// answers its generic 500 and mints no subscription.
// assertSaltErrorTrialDoor: /trial answers a generic 500 with no
// internal detail and registers no claim when the salt read fails.
func assertSaltErrorTrialDoor(t *testing.T, app *tests.TestApp, email string) {
	t.Helper()
	e, rec := sliceMEvent(
		&sliceMFaultApp{App: app, failQuery: trialFraudCollection, failQueryAt: 1},
		http.MethodPost, trialPath, "",
		`{"hardware_fingerprint":"`+trialFP2+`","platform":"linux","app_version":"0.0.44","email":"`+email+`"}`)
	var handlerErr error
	out := tfCaptureLog(t, func() { handlerErr = handleTrial(e.App)(e) })
	if handlerErr != nil {
		t.Fatalf("handleTrial returned error: %v", handlerErr)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("/trial with salt DB error = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "injected fault") ||
		strings.Contains(rec.Body.String(), "TRIAL_ALREADY_CLAIMED") {
		t.Errorf("/trial 500 body leaks detail or denial: %s", rec.Body.String())
	}
	tfAssertLogClean(t, out, email, trialFP2)
	if rows, findErr := app.FindRecordsByFilter("trial_registrations", "", "", 0, 0); findErr != nil || len(rows) != 0 {
		t.Errorf("trial registrations after refused check = %d (err %v), want 0", len(rows), findErr)
	}
}

// assertSaltErrorActivateDoor: activation answers its generic 500,
// mints no subscription, and leaves the trial key unused.
func assertSaltErrorActivateDoor(t *testing.T, app *tests.TestApp) {
	t.Helper()
	seedTrialKey(t, app, "OZ-TF-SALTERR-1", "plus", "unused", "2099-12-31 23:59:59.000Z")
	e, rec := sliceMEvent(
		&sliceMFaultApp{App: app, failQuery: trialFraudCollection, failQueryAt: 1},
		http.MethodPost, "/api/v1/license/activate", "",
		`{"key":"OZ-TF-SALTERR-1","email":"activate-salt-error@example.com","machine_id":"`+trialFP2+`","phone":"081234567890"}`)
	if err := handleActivate(e.App)(e); err != nil {
		t.Fatalf("handleActivate returned error: %v", err)
	}
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("activate with salt DB error = %d, want 500: %s", rec.Code, rec.Body.String())
	}
	if strings.Contains(rec.Body.String(), "injected fault") ||
		strings.Contains(rec.Body.String(), "TRIAL_ALREADY_CLAIMED") {
		t.Errorf("activate 500 body leaks detail or denial: %s", rec.Body.String())
	}
	if subs, findErr := app.FindRecordsByFilter("subscriptions", "", "", 0, 0); findErr != nil || len(subs) != 0 {
		t.Errorf("subscriptions after refused activation = %d (err %v), want 0 minted", len(subs), findErr)
	}
	key, findErr := app.FindFirstRecordByData("license_keys", "key", "OZ-TF-SALTERR-1")
	if findErr != nil {
		t.Fatalf("refetch trial key: %v", findErr)
	}
	if status := key.GetString("status"); status != "unused" {
		t.Errorf("trial key status = %q, want unused after refused activation", status)
	}
}

func TestTrialFraudBlocked_SaltReadDBErrorFailsClosed(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	const email = "salt-error@example.com"
	if _, err := retainTrialFraudHashes(app, email, []string{trialFP1}); err != nil {
		t.Fatalf("retain: %v", err)
	}
	// Control: healthy reads still block the retained claim.
	if blocked, err := trialFraudBlocked(app, email, trialFP1); err != nil || !blocked {
		t.Fatalf("healthy check = (%v, %v), want (true, nil)", blocked, err)
	}

	// failQueryAt=1 fails the first trial_fraud_hashes list query,
	// which is the salt read.
	faulty := &sliceMFaultApp{App: app, failQuery: trialFraudCollection, failQueryAt: 1}
	blocked, err := trialFraudBlocked(faulty, email, trialFP1)
	if blocked || !errors.Is(err, errInjectedFault) {
		t.Fatalf("salt DB error check = (%v, %v), want (false, wrapped injected fault)", blocked, err)
	}

	assertSaltErrorTrialDoor(t, app, email)
	assertSaltErrorActivateDoor(t, app)
}

// An entry-lookup database error is not "no match": the check errors
// and enforceTrialLock propagates a non-denial error (which the
// activation handler already renders as the fail-closed generic 500).
func TestTrialFraudBlocked_EntryLookupDBErrorFailsClosed(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	const email = "entry-error@example.com"
	if _, err := retainTrialFraudHashes(app, email, []string{trialFP1}); err != nil {
		t.Fatalf("retain: %v", err)
	}
	if blocked, err := trialFraudBlocked(app, email, trialFP1); err != nil || !blocked {
		t.Fatalf("healthy check = (%v, %v), want (true, nil)", blocked, err)
	}
	if blocked, err := trialFraudBlocked(app, "unrelated@example.com", trialFP2); err != nil || blocked {
		t.Fatalf("unrelated check = (%v, %v), want (false, nil) no-rows continue", blocked, err)
	}

	// failQueryAt beyond the salt read: the salt list query succeeds,
	// the entry FindFirstRecordByData fails.
	faulty := &sliceMFaultApp{App: app, failQuery: trialFraudCollection, failQueryAt: 99}
	blocked, err := trialFraudBlocked(faulty, email, trialFP1)
	if blocked || !errors.Is(err, errInjectedFault) {
		t.Fatalf("entry DB error check = (%v, %v), want (false, wrapped injected fault)", blocked, err)
	}

	seedTenant(t, app, "tfentrytenant01", "tfentrytenant01-key", "active")
	faulty = &sliceMFaultApp{App: app, failQuery: trialFraudCollection, failQueryAt: 99}
	lockErr := enforceTrialLock(faulty, trialFP1, "", "tfentrytenant01", 14)
	if lockErr == nil || !errors.Is(lockErr, errInjectedFault) {
		t.Fatalf("enforceTrialLock with entry DB error = %v, want wrapped injected fault", lockErr)
	}
	if _, denied := lockErr.(*trialLockDenied); denied {
		t.Errorf("enforceTrialLock rendered a DB error as a denial: %v", lockErr)
	}
}

// A collection-lookup database error (not "absent") fails closed too:
// it must not be read as an unprovisioned deployment.
func TestTrialFraudBlocked_CollectionLookupDBErrorFailsClosed(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	faulty := &sliceMFaultApp{App: app, failCollection: trialFraudCollection}
	blocked, err := trialFraudBlocked(faulty, "lookup-error@example.com", trialFP1)
	if blocked || !errors.Is(err, errInjectedFault) {
		t.Fatalf("collection lookup DB error check = (%v, %v), want (false, wrapped injected fault)", blocked, err)
	}
}

// An absent collection can hold no retained rows, so the claim is
// allowed (degrade, never brick) — but loudly, with no PII in the log,
// and /trial still registers the claim.
func TestTrialFraudBlocked_AbsentCollectionAllowsWithWarning(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("delete collection: %v", err)
	}

	const email = "absent-collection@example.com"
	var blocked bool
	var checkErr error
	out := tfCaptureLog(t, func() {
		blocked, checkErr = trialFraudBlocked(app, email, trialFP1)
	})
	if blocked || checkErr != nil {
		t.Fatalf("absent collection check = (%v, %v), want (false, nil) allow", blocked, checkErr)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "collection absent") {
		t.Errorf("absent collection log = %q, want a WARNING naming the absent collection", out)
	}
	tfAssertLogClean(t, out, email, trialFP1)

	e, rec := sliceMEvent(app, http.MethodPost, trialPath, "",
		`{"hardware_fingerprint":"`+trialFP1+`","platform":"linux","app_version":"0.0.44","email":"`+email+`"}`)
	if err := handleTrial(app)(e); err != nil {
		t.Fatalf("handleTrial returned error: %v", err)
	}
	if rec.Code != http.StatusOK {
		t.Fatalf("/trial without the collection = %d, want 200 degrade: %s", rec.Code, rec.Body.String())
	}
}

// Salt absent while retained rows exist: those hashes are orphaned and
// the lock is degraded. The claim is allowed per the documented
// anti-brick posture, with a WARNING naming the orphaned count and no
// email, device, salt, or retained hash in the log.
func TestTrialFraudBlocked_SaltAbsentWithRetainedRowsWarnsOrphaned(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	const email = "orphaned-lock@example.com"
	const device = "eeeeeeeeeeeeeee"
	if retained, err := retainTrialFraudHashes(app, email, []string{device}); err != nil || retained != 3 {
		t.Fatalf("retain = (%d, %v), want (3, nil)", retained, err)
	}
	salt := tfSaltRow(t, app).GetString("hash")
	hashes := tfRetainedHashes(t, app)
	tfDeleteSalt(t, app)

	var blocked bool
	var checkErr error
	out := tfCaptureLog(t, func() {
		blocked, checkErr = trialFraudBlocked(app, email, device)
	})
	if blocked || checkErr != nil {
		t.Fatalf("salt-absent check = (%v, %v), want (false, nil) degraded allow", blocked, checkErr)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "3 retained") ||
		!strings.Contains(out, "orphaned") {
		t.Errorf("salt-absent log = %q, want a WARNING naming the 3 orphaned retained rows", out)
	}
	tfAssertLogClean(t, out, append([]string{email, device, salt}, hashes...)...)
}

// Salt absent with no retained rows is the unprovisioned shape: still
// a loud WARNING, but a distinct one that does not claim orphaned
// rows, and the activation lock lets the claim through.
func TestTrialFraudBlocked_SaltAbsentNoRetainedRowsWarnsUnprovisioned(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	salt := tfSaltRow(t, app).GetString("hash")
	tfDeleteSalt(t, app)

	const email = "unprovisioned@example.com"
	var blocked bool
	var checkErr error
	out := tfCaptureLog(t, func() {
		blocked, checkErr = trialFraudBlocked(app, email, trialFP1)
	})
	if blocked || checkErr != nil {
		t.Fatalf("salt-absent check = (%v, %v), want (false, nil) allow", blocked, checkErr)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "no retained") ||
		!strings.Contains(out, "unprovisioned") {
		t.Errorf("salt-absent log = %q, want a WARNING naming the unprovisioned shape", out)
	}
	if strings.Contains(out, "orphaned") {
		t.Errorf("salt-absent log = %q, must not claim orphaned rows when none exist", out)
	}
	tfAssertLogClean(t, out, email, trialFP1, salt)

	seedTenant(t, app, "tfsaltabsent001", "tfsaltabsent001-key", "active")
	if err := enforceTrialLock(app, trialFP1, "", "tfsaltabsent001", 14); err != nil {
		t.Errorf("enforceTrialLock without a salt = %v, want degraded allow", err)
	}
}

// A salt row blanked by a raw write is the salt-absent anomaly, not a
// usable empty key and not a silent allow: WARNING plus the orphaned
// retained count.
func TestTrialFraudBlocked_EmptySaltHashWarnsOrphaned(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	const email = "empty-salt@example.com"
	if retained, err := retainTrialFraudHashes(app, email, []string{trialFP1}); err != nil || retained != 3 {
		t.Fatalf("retain = (%d, %v), want (3, nil)", retained, err)
	}
	hashes := tfRetainedHashes(t, app)
	sliceMRaw(t, app,
		"UPDATE "+trialFraudCollection+" SET hash = '' WHERE id = {:id}",
		map[string]any{"id": tfSaltRow(t, app).Id})

	var blocked bool
	var checkErr error
	out := tfCaptureLog(t, func() {
		blocked, checkErr = trialFraudBlocked(app, email, trialFP1)
	})
	if blocked || checkErr != nil {
		t.Fatalf("empty-salt check = (%v, %v), want (false, nil) degraded allow", blocked, checkErr)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "empty") ||
		!strings.Contains(out, "3 retained") || !strings.Contains(out, "orphaned") {
		t.Errorf("empty-salt log = %q, want a WARNING naming the empty salt and 3 orphaned rows", out)
	}
	tfAssertLogClean(t, out, append([]string{email, trialFP1}, hashes...)...)

	// A whitespace-only salt is the same anomaly, not a usable key.
	sliceMRaw(t, app,
		"UPDATE "+trialFraudCollection+" SET hash = '   ' WHERE id = {:id}",
		map[string]any{"id": tfSaltRow(t, app).Id})
	out = tfCaptureLog(t, func() {
		blocked, checkErr = trialFraudBlocked(app, email, trialFP1)
	})
	if blocked || checkErr != nil {
		t.Fatalf("whitespace-salt check = (%v, %v), want (false, nil) degraded allow", blocked, checkErr)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "empty") {
		t.Errorf("whitespace-salt log = %q, want the empty-salt WARNING", out)
	}
}

// No-rows answers from the salt read and from the retained-row count
// classify as absent, not as database failures; a real database error
// counting retained rows (salt already absent) fails closed instead of
// guessing whether the lock is orphaned.
func TestTrialFraudBlocked_NoRowsVersusCountDBError(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()

	// Salt read answers no-rows while the (real) salt row exists: the
	// retained count is genuinely zero, so this is the unprovisioned
	// warning shape.
	var blocked bool
	var checkErr error
	out := tfCaptureLog(t, func() {
		blocked, checkErr = trialFraudBlocked(
			&tfNoRowsApp{App: app, failSaltNoRows: true},
			"no-rows-salt@example.com", trialFP1)
	})
	if blocked || checkErr != nil {
		t.Fatalf("salt no-rows check = (%v, %v), want (false, nil) allow", blocked, checkErr)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "no retained") {
		t.Errorf("salt no-rows log = %q, want the unprovisioned WARNING", out)
	}

	// Salt genuinely absent and the retained count answers no-rows:
	// zero retained rows, same warning shape.
	tfDeleteSalt(t, app)
	out = tfCaptureLog(t, func() {
		blocked, checkErr = trialFraudBlocked(
			&tfNoRowsApp{App: app, failRetainedNoRows: true},
			"no-rows-count@example.com", trialFP1)
	})
	if blocked || checkErr != nil {
		t.Fatalf("count no-rows check = (%v, %v), want (false, nil) allow", blocked, checkErr)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "no retained") {
		t.Errorf("count no-rows log = %q, want the unprovisioned WARNING", out)
	}

	// Salt absent and the retained count hits a real DB error
	// (second list query): fail closed.
	faulty := &sliceMFaultApp{App: app, failQuery: trialFraudCollection, failQueryAt: 2}
	blocked, checkErr = trialFraudBlocked(faulty, "count-error@example.com", trialFP1)
	if blocked || !errors.Is(checkErr, errInjectedFault) {
		t.Fatalf("count DB error check = (%v, %v), want (false, wrapped injected fault)", blocked, checkErr)
	}
}

// Retention without its collection keeps the erasure succeeding (a
// privacy right must not fail on an unprovisioned fraud collection),
// but the dropped lock is a WARNING naming how many entries of each
// kind were lost, with no email or device in the log.
func TestTrialFraudRetain_AbsentCollectionWarnsEntriesLost(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("delete collection: %v", err)
	}

	const email = "retention-lost@example.com"
	devices := []string{"ffffffffffffff1", "ffffffffffffff2"}
	var retained int
	var retainErr error
	out := tfCaptureLog(t, func() {
		retained, retainErr = retainTrialFraudHashes(app, email, devices)
	})
	if retained != 0 || retainErr != nil {
		t.Fatalf("retain without collection = (%d, %v), want (0, nil) erasure proceeds", retained, retainErr)
	}
	// 1 email + 2 device + 2 pair entries were not retained.
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "5") ||
		!strings.Contains(out, "1 email") || !strings.Contains(out, "2 device") ||
		!strings.Contains(out, "2 pair") {
		t.Errorf("retention-skip log = %q, want a WARNING naming 5 lost entries by kind", out)
	}
	tfAssertLogClean(t, out, append([]string{email}, devices...)...)
}
