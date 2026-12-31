package main

// Coverage for the trial-fraud retention primitives themselves: the HMAC
// construction, the exact email/device/pair row shape retainTrialFraudHashes
// writes, idempotent re-retention, blank-input handling, pair-only
// isolation, and device-fingerprint canonicalization between the bare
// 64-hex form and the hw_-prefixed form of the same fingerprint.

import (
	"reflect"
	"sort"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// tfCovApp builds the shared test app. dashboardMux goes through
// newTestAppFactory/registerTestRoutes, which ensure the
// trial_fraud_hashes collection and its salt row, mirroring boot.
func tfCovApp(t *testing.T) *tests.TestApp {
	t.Helper()
	app, _ := dashboardMux(t)
	t.Cleanup(app.Cleanup)
	return app
}

// tfCovRetainedRows returns the retained hash rows, excluding the salt row.
func tfCovRetainedRows(t *testing.T, app *tests.TestApp) []*core.Record {
	t.Helper()
	rows, err := app.FindRecordsByFilter(trialFraudCollection, "kind != {:salt}", "", 0, 0, map[string]any{"salt": "salt"})
	if err != nil {
		t.Fatalf("find retained trial fraud rows: %v", err)
	}
	return rows
}

func tfCovKindCounts(rows []*core.Record) map[string]int {
	counts := map[string]int{}
	for _, row := range rows {
		counts[row.GetString("kind")]++
	}
	return counts
}

// tfCovRowSnapshot identifies rows by id, kind, and hash so a re-retain can
// be proven to have left the stored rows untouched, not merely equal in
// number.
func tfCovRowSnapshot(rows []*core.Record) []string {
	snapshot := make([]string, 0, len(rows))
	for _, row := range rows {
		snapshot = append(snapshot, row.Id+"|"+row.GetString("kind")+"|"+row.GetString("hash"))
	}
	sort.Strings(snapshot)
	return snapshot
}

func tfCovRetain(t *testing.T, app *tests.TestApp, email string, devices []string) int {
	t.Helper()
	retained, err := retainTrialFraudHashes(app, email, devices)
	if err != nil {
		t.Fatalf("retainTrialFraudHashes(%q, %q): %v", email, devices, err)
	}
	return retained
}

func tfCovAssertBlocked(t *testing.T, app *tests.TestApp, email, device string, want bool, label string) {
	t.Helper()
	got, err := trialFraudBlocked(app, email, device)
	if err != nil {
		t.Errorf("%s: trialFraudBlocked(%q, %q) error = %v, want nil", label, email, device, err)
	}
	if got != want {
		t.Errorf("%s: trialFraudBlocked(%q, %q) = %v, want %v", label, email, device, got, want)
	}
}

// The hash construction is pinned by golden vectors computed independently
// (HMAC-SHA-256, key = the salt string bytes, message =
// "kasirmu-trial-fraud-v1|<kind>|<value>"), so a silent change to the
// domain prefix, separator, kind placement, or key handling fails here
// instead of quietly orphaning every retained hash. Kind, salt, and value
// must each domain-separate the result.
func TestTrialFraudCovHashGoldenVectorAndDomainSeparation(t *testing.T) {
	const salt = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
	const value = "golden@example.com"

	if got, want := trialFraudHash(salt, "email", value), "48346ae1118b7404dbffc73ff70cf9fc16983ef08bd94b24c59e6340acbcaf8e"; got != want {
		t.Errorf("email golden vector: got %q, want %q", got, want)
	}
	// Same value under a different kind is a different hash, pinned too:
	// the kind is part of the HMAC message, not just a row label.
	if got, want := trialFraudHash(salt, "device", value), "b790993698c28554b3e4ed2f430adc05404c2fea2c89292897a9cf5c44bd3ff3"; got != want {
		t.Errorf("device golden vector: got %q, want %q", got, want)
	}
	if got := trialFraudHash(salt, "email", value); got != trialFraudHash(salt, "email", value) {
		t.Errorf("hash is not deterministic: %q", got)
	}

	byKind := map[string]string{
		"email":  trialFraudHash(salt, "email", value),
		"device": trialFraudHash(salt, "device", value),
		"pair":   trialFraudHash(salt, "pair", value),
	}
	seen := map[string]string{}
	for kind, hash := range byKind {
		if other, dup := seen[hash]; dup {
			t.Errorf("kind %q and %q collide on hash %q for the same value", kind, other, hash)
		}
		seen[hash] = kind
	}
	if got := trialFraudHash(strings.Repeat("f", 64), "email", value); got == byKind["email"] {
		t.Errorf("changing the salt did not change the hash: %q", got)
	}
	if got := trialFraudHash(salt, "email", "other@example.com"); got == byKind["email"] {
		t.Errorf("changing the value did not change the hash: %q", got)
	}
}

// Retaining one email with two distinct devices (one listed twice in
// different case/spacing) writes exactly five rows — one email, two
// device, two pair — holding exactly the hashes of the normalized values,
// with no readable PII. Case/space variants of the email and of a device
// are then blocked, alone and together; an unrelated pair is not.
func TestTrialFraudCovRetainExactShapeAndBlockedVariants(t *testing.T) {
	app := tfCovApp(t)

	retained := tfCovRetain(t, app, "  Mixed.Case@Example.COM ", []string{
		"  AAAAAAAAAAAAAAA ", "aaaaaaaaaaaaaaa", " BBBBBBBBBBBBBBB ",
	})
	if retained != 5 {
		t.Fatalf("retained = %d, want 5 (1 email + 2 device + 2 pair)", retained)
	}
	rows := tfCovRetainedRows(t, app)
	if len(rows) != 5 {
		t.Fatalf("retained rows = %d, want 5", len(rows))
	}
	if got, want := tfCovKindCounts(rows), map[string]int{"email": 1, "device": 2, "pair": 2}; !reflect.DeepEqual(got, want) {
		t.Errorf("kind counts = %v, want %v", got, want)
	}

	const email = "mixed.case@example.com"
	tfCovAssertRetainedHashes(t, rows, tfCovExpectedRetainedHashes(t, app, email))

	tfCovAssertBlocked(t, app, " MIXED.CASE@EXAMPLE.COM ", "unrelated-device", true, "email variant on new device")
	tfCovAssertBlocked(t, app, "fresh@example.com", " AAAAAAAAAAAAAAA ", true, "device variant under new email")
	tfCovAssertBlocked(t, app, " Mixed.Case@example.com", " BBBBBBBBBBBBBBB ", true, "email and device variants together")
	tfCovAssertBlocked(t, app, "unrelated@example.com", "unrelated-device", false, "unrelated email and device")
}

// tfCovExpectedRetainedHashes is the exact hash set retaining the
// normalized email with the two retained devices must write:
// one email, two device, and two pair hashes under the app's salt.
func tfCovExpectedRetainedHashes(t *testing.T, app *tests.TestApp, email string) map[string]string {
	t.Helper()
	salt := trialFraudSalt(app)
	if salt == "" {
		t.Fatal("trial fraud salt missing after test app setup")
	}
	wantHashes := map[string]string{}
	for _, e := range []trialFraudEntry{
		{kind: "email", value: email},
		{kind: "device", value: "aaaaaaaaaaaaaaa"},
		{kind: "device", value: "bbbbbbbbbbbbbbb"},
		{kind: "pair", value: email + "|aaaaaaaaaaaaaaa"},
		{kind: "pair", value: email + "|bbbbbbbbbbbbbbb"},
	} {
		wantHashes[trialFraudHash(salt, e.kind, e.value)] = e.kind
	}
	return wantHashes
}

// tfCovAssertRetainedHashes pins the retained rows to exactly the
// expected hash set, each hash well-formed and no row leaking PII.
func tfCovAssertRetainedHashes(t *testing.T, rows []*core.Record, wantHashes map[string]string) {
	t.Helper()
	gotHashes := map[string]string{}
	for _, row := range rows {
		hash := row.GetString("hash")
		gotHashes[hash] = row.GetString("kind")
		tfCovAssertRetainedHashShape(t, hash)
		tfCovAssertRetainedRowNoPII(t, row)
	}
	if !reflect.DeepEqual(gotHashes, wantHashes) {
		t.Errorf("retained hashes = %v, want %v", gotHashes, wantHashes)
	}
}

// tfCovAssertRetainedHashShape pins a retained hash to 64 chars of
// lowercase hex.
func tfCovAssertRetainedHashShape(t *testing.T, hash string) {
	t.Helper()
	if len(hash) != 64 {
		t.Errorf("retained hash %q is %d chars, want 64", hash, len(hash))
	}
	for _, c := range hash {
		if !('0' <= c && c <= '9' || 'a' <= c && c <= 'f') {
			t.Errorf("retained hash %q is not lowercase hex", hash)
			break
		}
	}
}

// tfCovAssertRetainedRowNoPII pins that no retained field carries a
// readable fragment of the email or either device.
func tfCovAssertRetainedRowNoPII(t *testing.T, row *core.Record) {
	t.Helper()
	for _, field := range []string{"hash", "kind"} {
		v := strings.ToLower(row.GetString(field))
		for _, pii := range []string{"mixed.case", "example.com", "device-alpha", "device-beta", "aaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbb"} {
			if strings.Contains(v, pii) {
				t.Errorf("retained %s leaks PII %q: %q", field, pii, v)
			}
		}
	}
}

// Re-retaining the same email/devices (even reordered and re-cased) is a
// no-op: zero new rows and the stored rows byte-identical. A second email
// on an already-retained device adds exactly its email and pair rows; the
// device row is shared, not duplicated.
func TestTrialFraudCovRetainIdempotentAndSecondEmailSameDevice(t *testing.T) {
	app := tfCovApp(t)

	if got := tfCovRetain(t, app, "first@example.com", []string{"aaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbb"}); got != 5 {
		t.Fatalf("first retain = %d, want 5", got)
	}
	before := tfCovRowSnapshot(tfCovRetainedRows(t, app))

	if got := tfCovRetain(t, app, " FIRST@example.com ", []string{" BBBBBBBBBBBBBBB", "AAAAAAAAAAAAAAA "}); got != 0 {
		t.Errorf("idempotent re-retain = %d, want 0", got)
	}
	if after := tfCovRowSnapshot(tfCovRetainedRows(t, app)); !reflect.DeepEqual(after, before) {
		t.Errorf("rows changed on idempotent re-retain:\nbefore %v\nafter  %v", before, after)
	}

	if got := tfCovRetain(t, app, "second@example.com", []string{"aaaaaaaaaaaaaaa"}); got != 2 {
		t.Errorf("second email on retained device retained = %d, want 2 (email + pair)", got)
	}
	rows := tfCovRetainedRows(t, app)
	if len(rows) != 7 {
		t.Fatalf("retained rows = %d, want 7", len(rows))
	}
	if got, want := tfCovKindCounts(rows), map[string]int{"email": 2, "device": 2, "pair": 3}; !reflect.DeepEqual(got, want) {
		t.Errorf("kind counts = %v, want %v", got, want)
	}
	tfCovAssertBlocked(t, app, "second@example.com", "unrelated-device", true, "second email on new device")
	tfCovAssertBlocked(t, app, "third@example.com", "bbbbbbbbbbbbbbb", true, "first tenant device under third email")
	tfCovAssertBlocked(t, app, "third@example.com", "unrelated-device", false, "unrelated email and device")
}

// Blank inputs retain and block nothing they should not: a blank email
// with a real device retains the device row only; whitespace-only devices
// retain nothing at all (no trial was consumed, so the email must stay
// free); blank email/device blocked checks are false.
func TestTrialFraudCovBlankInputs(t *testing.T) {
	t.Run("blank email retains device only", func(t *testing.T) {
		app := tfCovApp(t)

		if got := tfCovRetain(t, app, "   ", []string{" DDDDDDDDDDDDDDD "}); got != 1 {
			t.Fatalf("retained = %d, want 1 (device only)", got)
		}
		rows := tfCovRetainedRows(t, app)
		if got, want := tfCovKindCounts(rows), map[string]int{"device": 1}; !reflect.DeepEqual(got, want) {
			t.Errorf("kind counts = %v, want %v", got, want)
		}
		tfCovAssertBlocked(t, app, "fresh@example.com", " DDDDDDDDDDDDDDD ", true, "retained device under fresh email")
		tfCovAssertBlocked(t, app, "", "ddddddddddddddd", true, "retained device with blank email")
		tfCovAssertBlocked(t, app, "fresh@example.com", "other-device", false, "fresh email on other device")
		tfCovAssertBlocked(t, app, "fresh@example.com", "", false, "no email row was retained")
		tfCovAssertBlocked(t, app, "", "", false, "both blank")
		tfCovAssertBlocked(t, app, "  ", " ", false, "both whitespace")
	})

	t.Run("whitespace devices retain nothing", func(t *testing.T) {
		app := tfCovApp(t)

		if got := tfCovRetain(t, app, "someone@example.com", []string{"", "  ", "\t"}); got != 0 {
			t.Errorf("retained = %d, want 0", got)
		}
		if got := tfCovRetain(t, app, "someone@example.com", nil); got != 0 {
			t.Errorf("retained with no devices = %d, want 0", got)
		}
		if rows := tfCovRetainedRows(t, app); len(rows) != 0 {
			t.Errorf("retained rows = %d, want 0", len(rows))
		}
		tfCovAssertBlocked(t, app, "someone@example.com", "any-device", false, "email stays free without a claimed device")
		tfCovAssertBlocked(t, app, "someone@example.com", "", false, "email alone")
		tfCovAssertBlocked(t, app, "", "", false, "both blank")
	})
}

// A lone pair row blocks only that exact (email, device) combination: the
// same email on another device, another email on the same device, and
// either side alone all pass. This pins the pair kind's domain separation
// in the lookup, not just in the hash function.
func TestTrialFraudCovPairOnlyIsolation(t *testing.T) {
	app := tfCovApp(t)

	salt := trialFraudSalt(app)
	if salt == "" {
		t.Fatal("trial fraud salt missing after test app setup")
	}
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find %s collection: %v", trialFraudCollection, err)
	}
	const email = "pair-only@example.com"
	const device = "ccccccccccccccc"
	rec := core.NewRecord(coll)
	rec.Set("hash", trialFraudHash(salt, "pair", email+"|"+device))
	rec.Set("kind", "pair")
	rec.Set("retained_at", time.Now().UTC())
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed pair row: %v", err)
	}
	if rows := tfCovRetainedRows(t, app); len(rows) != 1 {
		t.Fatalf("retained rows = %d, want the single seeded pair row", len(rows))
	}

	tfCovAssertBlocked(t, app, email, device, true, "exact pair")
	tfCovAssertBlocked(t, app, " PAIR-ONLY@EXAMPLE.COM ", " CCCCCCCCCCCCCCC ", true, "exact pair in variant case/spacing")
	tfCovAssertBlocked(t, app, email, "other-device", false, "same email, other device")
	tfCovAssertBlocked(t, app, "other@example.com", device, false, "other email, same device")
	tfCovAssertBlocked(t, app, email, "", false, "email alone")
	tfCovAssertBlocked(t, app, "", device, false, "device alone")
	tfCovAssertBlocked(t, app, "unrelated@example.com", "unrelated-device", false, "unrelated pair")
}

// The same physical device reaches retention and claim checks in two
// spellings: the bare 64-hex fingerprint and its hw_-prefixed form. Both
// directions must match, or erasing a tenant retained under one spelling
// leaves the other spelling free to claim a fresh trial.
//
// RED expectation: until production canonicalizes the two spellings to one
// form before hashing, the cross-spelling assertions below fail while the
// same-spelling controls pass.
func TestTrialFraudCovBareHexAndHwPrefixedDeviceCanonicalization(t *testing.T) {
	bare := strings.Repeat("0123456789abcdef", 4) // 64 hex chars
	if len(bare) != 64 {
		t.Fatalf("bare fingerprint fixture is %d chars, want 64", len(bare))
	}

	t.Run("retained bare, claimed hw-prefixed", func(t *testing.T) {
		app := tfCovApp(t)

		if got := tfCovRetain(t, app, "", []string{bare}); got != 1 {
			t.Fatalf("retained = %d, want 1 (device only)", got)
		}
		tfCovAssertBlocked(t, app, "fresh@example.com", bare, true, "control: same bare spelling")
		tfCovAssertBlocked(t, app, "fresh@example.com", "hw_"+bare, true, "hw_-prefixed spelling of retained bare fingerprint")
	})

	t.Run("retained hw-prefixed, claimed bare", func(t *testing.T) {
		app := tfCovApp(t)

		if got := tfCovRetain(t, app, "", []string{"hw_" + bare}); got != 1 {
			t.Fatalf("retained = %d, want 1 (device only)", got)
		}
		tfCovAssertBlocked(t, app, "fresh@example.com", "hw_"+bare, true, "control: same hw_-prefixed spelling")
		tfCovAssertBlocked(t, app, "fresh@example.com", bare, true, "bare spelling of retained hw_-prefixed fingerprint")
	})
}
