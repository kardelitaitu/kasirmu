package main

// Email canonicalization, garbage-device handling, and retention expiry
// for trial-fraud hashes. Canonicalization is fraud-hashing only: it
// never changes account identity, it only decides which spellings of an
// erased email hash to the same retained row.

import (
	"testing"

	"github.com/pocketbase/dbx"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

func tfSeedRow(t *testing.T, app *tests.TestApp, kind, value string, retainedAt time.Time) {
	t.Helper()
	salt := trialFraudSalt(app)
	if salt == "" {
		t.Fatal("salt missing")
	}
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("hash", trialFraudHash(salt, kind, value))
	rec.Set("kind", kind)
	rec.Set("retained_at", retainedAt)
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed %s row: %v", kind, err)
	}
}

// Plus-tags fold on every domain; Gmail/googlemail dots fold and the
// domain canonicalizes to gmail.com; dots on other domains are kept, so
// distinct mailboxes there stay distinct.
func TestTrialFraudEmailCanonicalVariants(t *testing.T) {
	app := tfCovApp(t)
	if got := tfCovRetain(t, app, "A.B+promo@GoogleMail.com", []string{trialFP1}); got != 3 {
		t.Fatalf("retained = %d, want 3", got)
	}
	for _, email := range []string{"ab@gmail.com", "a.b@gmail.com", "ab+other@googlemail.com", " A.B@GMAIL.COM "} {
		tfCovAssertBlocked(t, app, email, trialFP2, true, "gmail variant "+email)
	}
	tfCovAssertBlocked(t, app, "ab@example.com", trialFP2, false, "same local, other domain")
	tfCovAssertBlocked(t, app, "a.bc@gmail.com", trialFP2, false, "different gmail mailbox")

	app2 := tfCovApp(t)
	if got := tfCovRetain(t, app2, "first.last+tag@example.com", []string{trialFP1}); got != 3 {
		t.Fatalf("retained = %d, want 3", got)
	}
	tfCovAssertBlocked(t, app2, "first.last@example.com", trialFP2, true, "plus-tag folded")
	tfCovAssertBlocked(t, app2, "first.last+other@example.com", trialFP2, true, "other plus-tag folded")
	tfCovAssertBlocked(t, app2, "firstlast@example.com", trialFP2, false, "dots kept off gmail")
	tfCovAssertBlocked(t, app2, "first.last@example.com.", trialFP2, true, "trailing-dot domain")
}

// Rows retained before canonicalization hold the legacy spelling's hash.
// A check in that same spelling still matches (dual-check), while a
// check in a different spelling of the same mailbox cannot be matched
// to the legacy row — it expires out under the retention period.
func TestTrialFraudLegacyEmailDualCheck(t *testing.T) {
	app := tfCovApp(t)
	tfSeedRow(t, app, "email", "legacy+tag@example.com", time.Now().UTC())
	tfSeedRow(t, app, "pair", "legacy+tag@example.com|"+trialFP1, time.Now().UTC())
	tfCovAssertBlocked(t, app, "legacy+tag@example.com", trialFP2, true, "legacy spelling still blocks")
	tfCovAssertBlocked(t, app, "legacy@example.com", trialFP2, false, "canonical spelling cannot match legacy row")
}

// Garbage device strings retain no device/pair rows; the email row is
// still retained so the email lock survives a malformed fingerprint.
func TestTrialFraudGarbageDeviceEmailOnly(t *testing.T) {
	app := tfCovApp(t)
	if got := tfCovRetain(t, app, "gone@example.com", []string{"garbage!!", "not a device", "zzzzzzzzzzzzzzz"}); got != 1 {
		t.Fatalf("retained = %d, want 1 (email only)", got)
	}
	if got, want := tfCovKindCounts(tfCovRetainedRows(t, app)), map[string]int{"email": 1}; len(got) != 1 || got["email"] != want["email"] {
		t.Errorf("kind counts = %v, want %v", got, want)
	}
	tfCovAssertBlocked(t, app, "gone@example.com", trialFP1, true, "email lock retained")
	tfCovAssertBlocked(t, app, "fresh@example.com", "garbage!!", false, "garbage device blocks nobody")

	app2 := tfCovApp(t)
	if got := tfCovRetain(t, app2, "gone@example.com", []string{"garbage!!", trialFP1}); got != 3 {
		t.Fatalf("mixed retained = %d, want 3 (email+device+pair)", got)
	}
	tfCovAssertBlocked(t, app2, "fresh@example.com", trialFP1, true, "valid device retained")
}

// Retained rows expire after the retention period: boot ensure and the
// retain path purge them (bounded batch), the salt never expires, and
// an expired match does not block even before a purge runs.
func TestTrialFraudRetentionExpiry(t *testing.T) {
	app := tfCovApp(t)
	now := time.Now().UTC()
	old := now.AddDate(-2, 0, -1)
	tfSeedRow(t, app, "email", "old@example.com", old)
	tfSeedRow(t, app, "device", trialFP1, old)
	tfSeedRow(t, app, "email", "recent@example.com", now.AddDate(-1, 0, 0))
	// Age the salt past the period too: it must survive every purge.
	saltRow := trialFraudSaltRow(app)
	saltRow.Set("retained_at", old)
	if err := app.Save(saltRow); err != nil {
		t.Fatalf("age salt: %v", err)
	}

	tfCovAssertBlocked(t, app, "old@example.com", trialFP2, false, "expired email row does not block")
	tfCovAssertBlocked(t, app, "fresh@example.com", trialFP1, false, "expired device row does not block")
	tfCovAssertBlocked(t, app, "recent@example.com", trialFP2, true, "recent row still blocks")

	if err := ensureTrialFraudHashes(app); err != nil {
		t.Fatalf("ensure: %v", err)
	}
	rows := tfCovRetainedRows(t, app)
	if len(rows) != 1 {
		t.Fatalf("retained rows after ensure purge = %d, want 1 (recent only)", len(rows))
	}
	if trialFraudSalt(app) == "" {
		t.Fatal("salt purged; it must never expire")
	}

	// Retain path purges too.
	tfSeedRow(t, app, "email", "older@example.com", old)
	if got := tfCovRetain(t, app, "new@example.com", []string{trialFP2}); got != 3 {
		t.Fatalf("retained = %d, want 3", got)
	}
	tfCovAssertBlocked(t, app, "older@example.com", trialFP1, false, "retain-path purge removed expired row")
	if rows := tfCovRetainedRows(t, app); len(rows) != 4 {
		t.Errorf("rows = %d, want 4 (recent + new email/device/pair)", len(rows))
	}
}

// Boundary: a row retained exactly one period ago is expired; one
// second inside the period is not. Driven through the clock seam.
func TestTrialFraudRetentionExpiryBoundary(t *testing.T) {
	app := tfCovApp(t)
	fixed := time.Date(2029, 6, 15, 12, 0, 0, 0, time.UTC) // fixed-date: injected clock seam
	orig := trialFraudNow
	trialFraudNow = func() time.Time { return fixed }
	t.Cleanup(func() { trialFraudNow = orig })

	cutoff := fixed.AddDate(-2, 0, 0)
	tfSeedRow(t, app, "email", "boundary@example.com", cutoff)
	tfSeedRow(t, app, "email", "inside@example.com", cutoff.Add(time.Second))
	purged, err := purgeExpiredTrialFraudHashes(app)
	if err != nil {
		t.Fatalf("purge: %v", err)
	}
	if purged != 1 {
		t.Errorf("purged = %d, want 1 (boundary row only)", purged)
	}
	tfCovAssertBlocked(t, app, "inside@example.com", trialFP1, true, "inside period still blocks")

	// Retain stamps retained_at from the same seam.
	if got := tfCovRetain(t, app, "stamped@example.com", []string{trialFP1}); got != 3 {
		t.Fatalf("retained = %d, want 3", got)
	}
	for _, row := range tfCovRetainedRows(t, app) {
		if row.GetDateTime("retained_at").Time().Equal(fixed) {
			return
		}
	}
	t.Error("no retained row stamped at the seam time")
}

// Canonicalization table, including the conservative edges: malformed
// addresses and tag-only local parts are not folded into a shared
// bucket, and IDN/unicode spellings are left distinct.
func TestTrialFraudCanonicalEmailTable(t *testing.T) {
	for in, want := range map[string]string{
		"  User+Tag@Example.COM ": "user@example.com",
		"a.b.c+tag@gmail.com":     "abc@gmail.com",
		"a.b@googlemail.com":      "ab@gmail.com",
		"a.b@example.com":         "a.b@example.com",
		"user@example.com.":       "user@example.com",
		"user@sub.gmail.com":      "user@sub.gmail.com",
		"not-an-email":            "not-an-email",
		"@example.com":            "@example.com",
		"user@":                   "user@",
		"a@b@example.com":         "a@b@example.com",
		"+tag@example.com":        "+tag@example.com",
		"":                        "",
	} {
		if got := canonicalTrialFraudEmail(in); got != want {
			t.Errorf("canonicalTrialFraudEmail(%q) = %q, want %q", in, got, want)
		}
	}
}

type tfPurgeFaultApp struct {
	core.App
	failFilter bool
	failDelete bool
}

func (a *tfPurgeFaultApp) FindRecordsByFilter(c any, filter, sort string, limit, offset int, params ...dbx.Params) ([]*core.Record, error) {
	if a.failFilter {
		return nil, errInjectedFault
	}
	return a.App.FindRecordsByFilter(c, filter, sort, limit, offset, params...)
}

func (a *tfPurgeFaultApp) Delete(model core.Model) error {
	if a.failDelete {
		return errInjectedFault
	}
	return a.App.Delete(model)
}

// Purge failures surface as errors on every path that runs it — boot
// ensure, retain, and the expired-match delete in the block check —
// rather than silently keeping expired rows or blocking on them.
func TestTrialFraudPurgeFaults(t *testing.T) {
	app := tfCovApp(t)
	old := time.Now().UTC().AddDate(-3, 0, 0)
	tfSeedRow(t, app, "email", "old@example.com", old)

	if _, err := purgeExpiredTrialFraudHashes(&tfPurgeFaultApp{App: app, failFilter: true}); err == nil {
		t.Error("purge with failing list: want error")
	}
	if _, err := purgeExpiredTrialFraudHashes(&tfPurgeFaultApp{App: app, failDelete: true}); err == nil {
		t.Error("purge with failing delete: want error")
	}
	if err := ensureTrialFraudHashes(&tfPurgeFaultApp{App: app, failDelete: true}); err == nil {
		t.Error("ensure with failing purge delete: want error")
	}
	if _, err := retainTrialFraudHashes(&tfPurgeFaultApp{App: app, failDelete: true}, "new@example.com", []string{trialFP1}); err == nil {
		t.Error("retain with failing purge delete: want error")
	}
	if _, err := trialFraudBlocked(&tfPurgeFaultApp{App: app, failDelete: true}, "old@example.com", trialFP1); err == nil {
		t.Error("blocked check with failing expired delete: want error")
	}
	// Nothing was deleted by the faulted purges.
	if rows := tfCovRetainedRows(t, app); len(rows) != 1 {
		t.Errorf("rows = %d, want the expired row still present", len(rows))
	}
}
