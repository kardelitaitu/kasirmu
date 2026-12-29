package main

// Slice A (trial_fraud salt singleton): the salt is the kind="salt" row
// of trial_fraud_hashes, but the only unique index was on hash, so two
// concurrent ensureTrialFraudSalt calls could mint two different salts
// and FindFirstRecordByData then picked an arbitrary one — retained
// hashes keyed by the other salt silently stopped matching. A lost salt
// was likewise re-minted silently, orphaning every retained hash with
// no trace in the logs.
//
// Pins: a partial unique index (kind) WHERE kind = 'salt' on both the
// create path and the existing-collection repair path, deterministic
// dedupe of pre-existing duplicate salts (earliest retained_at, then
// id) before the index is added, race-safe salt minting (a save that
// loses to a concurrent winner is success), deterministic earliest-salt
// reads, and a loud WARNING when a salt is minted over already-retained
// rows. No hash values or PII in any of the new log lines.

import (
	"bytes"
	"errors"
	"log"
	"os"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

const tfSaltSingletonIndex = "idx_trial_fraud_salt_singleton"

// tfAllSaltRows returns every salt row in deterministic primary order
// (retained_at asc, id asc).
func tfAllSaltRows(t *testing.T, app core.App) []*core.Record {
	t.Helper()
	rows, err := app.FindRecordsByFilter(trialFraudCollection,
		"kind = {:kind}", "+retained_at,+id", 0, 0,
		map[string]any{"kind": "salt"})
	if err != nil {
		t.Fatalf("find salt rows: %v", err)
	}
	return rows
}

func tfSeedSalt(t *testing.T, app core.App, hash string, retainedAt time.Time) *core.Record {
	t.Helper()
	return tfSeedSaltWithID(t, app, "", hash, retainedAt)
}

func tfSeedSaltWithID(t *testing.T, app core.App, id, hash string, retainedAt time.Time) *core.Record {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	rec := core.NewRecord(coll)
	if id != "" {
		rec.Id = id
	}
	rec.Set("hash", hash)
	rec.Set("kind", "salt")
	rec.Set("retained_at", retainedAt)
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed salt row: %v", err)
	}
	return rec
}

// tfStripSaltSingletonIndex reproduces a legacy deployment whose
// collection predates the singleton index: the index leaves both the
// collection metadata and sqlite, so duplicate salts can be seeded the
// way the old race created them.
func tfStripSaltSingletonIndex(t *testing.T, app core.App) {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	kept := coll.Indexes[:0]
	changed := false
	for _, idx := range coll.Indexes {
		if strings.Contains(idx, tfSaltSingletonIndex) {
			changed = true
			continue
		}
		kept = append(kept, idx)
	}
	if changed {
		coll.Indexes = kept
		if err := app.Save(coll); err != nil {
			t.Fatalf("strip singleton index from collection: %v", err)
		}
	}
	if _, err := app.DB().NewQuery(
		"DROP INDEX IF EXISTS " + tfSaltSingletonIndex).Execute(); err != nil {
		t.Fatalf("drop singleton index: %v", err)
	}
}

// tfSaltIndexSQL returns the sqlite DDL of the singleton index, or ""
// when sqlite has no such index — proving the DDL was actually created,
// not merely recorded in the collection metadata.
func tfSaltIndexSQL(t *testing.T, app core.App) string {
	t.Helper()
	rows, err := app.DB().NewQuery(
		`SELECT sql FROM sqlite_master WHERE type = 'index' AND name = {:name}`,
	).Bind(map[string]any{"name": tfSaltSingletonIndex}).Rows()
	if err != nil {
		t.Fatalf("query sqlite_master: %v", err)
	}
	defer rows.Close()
	if !rows.Next() {
		return ""
	}
	var ddl string
	if err := rows.Scan(&ddl); err != nil {
		t.Fatalf("scan index ddl: %v", err)
	}
	return ddl
}

func tfAssertSingletonIndexDDL(t *testing.T, app core.App) {
	t.Helper()
	ddl := tfSaltIndexSQL(t, app)
	if ddl == "" {
		t.Fatalf("sqlite has no %s index", tfSaltSingletonIndex)
	}
	upper := strings.ToUpper(ddl)
	if !strings.Contains(upper, "UNIQUE") ||
		!strings.Contains(ddl, "kind") ||
		!strings.Contains(ddl, "'salt'") {
		t.Errorf("singleton index DDL = %q, want a partial UNIQUE index on kind for 'salt' rows", ddl)
	}
}

// tfAssertSecondSaltRefused proves the index bites: a direct second
// salt insert is refused, while non-salt rows still insert freely (the
// index is partial, not unique on kind in general).
func tfAssertSecondSaltRefused(t *testing.T, app core.App) {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	second := core.NewRecord(coll)
	second.Set("hash", strings.Repeat("e", 64))
	second.Set("kind", "salt")
	second.Set("retained_at", time.Now().UTC())
	if err := app.Save(second); err == nil {
		t.Error("second salt row saved despite the singleton index")
	}
	for _, hash := range []string{strings.Repeat("a", 64), strings.Repeat("b", 64)} {
		row := core.NewRecord(coll)
		row.Set("hash", hash)
		row.Set("kind", "email")
		row.Set("retained_at", time.Now().UTC())
		if err := app.Save(row); err != nil {
			t.Errorf("non-salt row refused by the partial index: %v", err)
		}
	}
}

func tfCaptureLog(t *testing.T, fn func()) string {
	t.Helper()
	var buf bytes.Buffer
	log.SetOutput(&buf)
	defer log.SetOutput(os.Stderr)
	fn()
	return buf.String()
}

// A legacy collection with duplicate salts (the old race's residue) is
// deduped to the deterministic earliest salt, loudly, and gains the
// partial unique index; a second ensure is a quiet no-op.
func TestTrialFraudSaltSingleton_DedupesLegacyDuplicatesToEarliest(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfStripSaltSingletonIndex(t, app)

	earliest := strings.Repeat("1", 64)
	middle := strings.Repeat("2", 64)
	original := tfSaltRow(t, app).GetString("hash")
	tfSeedSalt(t, app, earliest, time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC))
	tfSeedSalt(t, app, middle, time.Date(2026, 1, 2, 0, 0, 0, 0, time.UTC))
	if got := len(tfAllSaltRows(t, app)); got != 3 {
		t.Fatalf("seeded salt rows = %d, want 3", got)
	}
	// Even before repair, the salt read is the deterministic earliest,
	// not whichever row sqlite happens to return first.
	if got := trialFraudSalt(app); got != earliest {
		t.Errorf("trialFraudSalt with duplicates = %q, want earliest %q", got, earliest)
	}

	var ensureErr error
	out := tfCaptureLog(t, func() { ensureErr = ensureTrialFraudHashes(app) })
	if ensureErr != nil {
		t.Fatalf("ensureTrialFraudHashes: %v", ensureErr)
	}
	rows := tfAllSaltRows(t, app)
	if len(rows) != 1 {
		t.Fatalf("salt rows after dedupe = %d, want exactly 1", len(rows))
	}
	if got := rows[0].GetString("hash"); got != earliest {
		t.Errorf("kept salt = %q, want earliest %q", got, earliest)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "2 duplicate") {
		t.Errorf("dedupe log = %q, want a WARNING naming the 2 removed duplicates", out)
	}
	for _, hash := range []string{earliest, middle, original} {
		if strings.Contains(out, hash) {
			t.Errorf("dedupe log leaked a salt hash: %q", out)
		}
	}
	tfAssertSingletonIndexDDL(t, app)
	tfAssertSecondSaltRefused(t, app)

	// Idempotent: the repaired collection ensures quietly, salt intact.
	out = tfCaptureLog(t, func() { ensureErr = ensureTrialFraudHashes(app) })
	if ensureErr != nil {
		t.Fatalf("second ensureTrialFraudHashes: %v", ensureErr)
	}
	if strings.Contains(out, "WARNING") {
		t.Errorf("second ensure logged a WARNING: %q", out)
	}
	if got := trialFraudSalt(app); got != earliest {
		t.Errorf("salt after second ensure = %q, want %q", got, earliest)
	}
}

// Equal retained_at salts dedupe by id asc, so the survivor never
// depends on insertion or scan order.
func TestTrialFraudSaltSingleton_DedupeTieBreaksByID(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfStripSaltSingletonIndex(t, app)
	tfDeleteSalt(t, app)

	same := time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC)
	tfSeedSaltWithID(t, app, "zzzzzzzzzzzzzzz", strings.Repeat("3", 64), same)
	tfSeedSaltWithID(t, app, "aaaaaaaaaaaaaaa", strings.Repeat("4", 64), same)

	if err := ensureTrialFraudHashes(app); err != nil {
		t.Fatalf("ensureTrialFraudHashes: %v", err)
	}
	rows := tfAllSaltRows(t, app)
	if len(rows) != 1 || rows[0].Id != "aaaaaaaaaaaaaaa" {
		t.Fatalf("salt rows after tie dedupe = %v, want only aaaaaaaaaaaaaaa", rows)
	}
	tfAssertSingletonIndexDDL(t, app)
}

// The create path (fresh deployment, or a collection dropped and
// re-ensured) carries the singleton index from the start and mints its
// first salt quietly.
func TestTrialFraudSaltSingleton_CreatePathHasIndexAndQuietMint(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		t.Fatalf("find collection: %v", err)
	}
	if err := app.Delete(coll); err != nil {
		t.Fatalf("drop collection: %v", err)
	}

	var ensureErr error
	out := tfCaptureLog(t, func() { ensureErr = ensureTrialFraudHashes(app) })
	if ensureErr != nil {
		t.Fatalf("ensureTrialFraudHashes: %v", ensureErr)
	}
	if strings.Contains(out, "WARNING") {
		t.Errorf("fresh create logged a WARNING: %q", out)
	}
	if got := len(tfAllSaltRows(t, app)); got != 1 {
		t.Fatalf("salt rows after create = %d, want 1", got)
	}
	tfAssertSingletonIndexDDL(t, app)
	tfAssertSecondSaltRefused(t, app)
}

// Concurrent salt minting ends with exactly one salt and no errors:
// losers of the unique-index race adopt the winner instead of failing.
func TestTrialFraudSaltSingleton_ConcurrentEnsureMintsOneSalt(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfDeleteSalt(t, app)

	// Widen the check-then-mint window deterministically: every worker
	// passes the no-salt check and stalls in the entropy draw before
	// any save lands, and each draws distinct salt bytes so the hash
	// unique index cannot mask the race. Without the singleton index
	// this mints one salt per worker.
	var draws atomic.Uint64
	stubRandRead(t, func(b []byte) (int, error) {
		n := draws.Add(1)
		time.Sleep(100 * time.Millisecond)
		for i := range b {
			b[i] = byte(n)
		}
		return len(b), nil
	})

	const workers = 16
	start := make(chan struct{})
	errs := make([]error, workers)
	var wg sync.WaitGroup
	for i := range workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			<-start
			errs[i] = ensureTrialFraudSalt(app)
		}()
	}
	close(start)
	wg.Wait()

	for i, err := range errs {
		if err != nil {
			t.Errorf("concurrent ensure %d = %v, want nil", i, err)
		}
	}
	if got := len(tfAllSaltRows(t, app)); got != 1 {
		t.Fatalf("salt rows after concurrent ensure = %d, want exactly 1", got)
	}
	if trialFraudSalt(app) == "" {
		t.Error("no readable salt after concurrent ensure")
	}
}

// tfWinnerFaultApp deterministically loses the mint race: the first
// salt save inserts a winner row through the underlying app, then
// reports failure, exactly as the unique index would refuse the loser.
type tfWinnerFaultApp struct {
	core.App
	winnerHash string
	fired      bool
}

func (a *tfWinnerFaultApp) Save(model core.Model) error {
	if rec, ok := model.(*core.Record); ok && rec != nil &&
		rec.Collection() != nil && rec.Collection().Name == trialFraudCollection &&
		rec.GetString("kind") == "salt" && !a.fired {
		a.fired = true
		coll, err := a.App.FindCollectionByNameOrId(trialFraudCollection)
		if err != nil {
			return err
		}
		winner := core.NewRecord(coll)
		winner.Set("hash", a.winnerHash)
		winner.Set("kind", "salt")
		winner.Set("retained_at", time.Now().UTC())
		if err := a.App.Save(winner); err != nil {
			return err
		}
		return errInjectedFault
	}
	return a.App.Save(model)
}

// A mint whose save fails because a concurrent winner landed first is
// success, and the winner's salt is the one kept.
func TestTrialFraudSaltSingleton_SaveLosingToWinnerIsSuccess(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfDeleteSalt(t, app)

	winner := strings.Repeat("5", 64)
	faulty := &tfWinnerFaultApp{App: app, winnerHash: winner}
	if err := ensureTrialFraudSalt(faulty); err != nil {
		t.Fatalf("ensureTrialFraudSalt losing to a winner = %v, want nil", err)
	}
	if got := len(tfAllSaltRows(t, app)); got != 1 {
		t.Fatalf("salt rows = %d, want exactly the winner", got)
	}
	if got := trialFraudSalt(app); got != winner {
		t.Errorf("salt = %q, want the winner %q", got, winner)
	}
}

// Re-minting after the salt was lost while retained hashes exist is
// loud: a WARNING naming the orphaned row count, with no hashes or PII.
func TestTrialFraudSaltSingleton_RemintOverRetainedRowsWarns(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	retained, err := retainTrialFraudHashes(app, "gone@test.com", []string{"111111111111111"})
	if err != nil || retained != 3 {
		t.Fatalf("retain = (%d, %v), want (3, nil)", retained, err)
	}
	oldSalt := trialFraudSalt(app)
	tfDeleteSalt(t, app)

	var ensureErr error
	out := tfCaptureLog(t, func() { ensureErr = ensureTrialFraudSalt(app) })
	if ensureErr != nil {
		t.Fatalf("ensureTrialFraudSalt: %v", ensureErr)
	}
	newSalt := trialFraudSalt(app)
	if newSalt == "" || newSalt == oldSalt {
		t.Fatalf("re-minted salt = %q, want a fresh salt distinct from %q", newSalt, oldSalt)
	}
	if !strings.Contains(out, "WARNING") || !strings.Contains(out, "3 retained") {
		t.Errorf("re-mint log = %q, want a WARNING naming the 3 retained rows", out)
	}
	for _, leak := range []string{oldSalt, newSalt, "gone@test.com", "111111111111111"} {
		if strings.Contains(out, leak) {
			t.Errorf("re-mint log leaked %q: %q", leak, out)
		}
	}
}

// A mint with no retained rows (fresh install shape) is quiet.
func TestTrialFraudSaltSingleton_FreshMintIsQuiet(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfDeleteSalt(t, app)
	if got := trialFraudSalt(app); got != "" {
		t.Fatalf("trialFraudSalt without a salt row = %q, want empty", got)
	}

	var ensureErr error
	out := tfCaptureLog(t, func() { ensureErr = ensureTrialFraudSalt(app) })
	if ensureErr != nil {
		t.Fatalf("ensureTrialFraudSalt: %v", ensureErr)
	}
	if strings.Contains(out, "WARNING") {
		t.Errorf("fresh mint logged a WARNING: %q", out)
	}
	if trialFraudSalt(app) == "" {
		t.Error("no salt after fresh mint")
	}
}

// Repair failures are boot-loud, never silent: a refused index save, a
// refused duplicate delete, and an unreadable salt list each abort
// ensure with the wrapped fault and leave the legacy state untouched.
func TestTrialFraudSaltSingleton_RepairFailuresAreLoud(t *testing.T) {
	t.Run("index save failure", func(t *testing.T) {
		app, _ := dashboardMux(t)
		defer app.Cleanup()
		tfStripSaltSingletonIndex(t, app)
		salt := trialFraudSalt(app)

		faulty := &tfFaultApp{App: app, failCollectionSave: true}
		err := ensureTrialFraudHashes(faulty)
		if !errors.Is(err, errInjectedFault) ||
			!strings.Contains(err.Error(), "salt singleton index") {
			t.Fatalf("ensure with a failing index save = %v, want the wrapped fault", err)
		}
		if ddl := tfSaltIndexSQL(t, app); ddl != "" {
			t.Errorf("singleton index exists after the refused save: %q", ddl)
		}
		if got := trialFraudSalt(app); got != salt {
			t.Errorf("salt disturbed by the refused index save: got %q, want %q", got, salt)
		}
	})

	t.Run("duplicate delete failure", func(t *testing.T) {
		app, _ := dashboardMux(t)
		defer app.Cleanup()
		tfStripSaltSingletonIndex(t, app)
		tfSeedSalt(t, app, strings.Repeat("6", 64),
			time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC))

		faulty := &sliceMFaultApp{App: app, failDelete: trialFraudCollection}
		err := ensureTrialFraudHashes(faulty)
		if !errors.Is(err, errInjectedFault) ||
			!strings.Contains(err.Error(), "duplicate trial fraud salt") {
			t.Fatalf("ensure with a failing duplicate delete = %v, want the wrapped fault", err)
		}
		if got := len(tfAllSaltRows(t, app)); got != 2 {
			t.Errorf("salt rows after refused dedupe = %d, want both untouched", got)
		}
		if ddl := tfSaltIndexSQL(t, app); ddl != "" {
			t.Errorf("singleton index added despite the refused dedupe: %q", ddl)
		}
	})

	t.Run("salt list failure", func(t *testing.T) {
		app, _ := dashboardMux(t)
		defer app.Cleanup()
		tfStripSaltSingletonIndex(t, app)

		faulty := &sliceMFaultApp{App: app, failQuery: trialFraudCollection}
		err := ensureTrialFraudHashes(faulty)
		if !errors.Is(err, errInjectedFault) ||
			!strings.Contains(err.Error(), "listing trial fraud salt rows") {
			t.Fatalf("ensure with an unreadable salt list = %v, want the wrapped fault", err)
		}
		if ddl := tfSaltIndexSQL(t, app); ddl != "" {
			t.Errorf("singleton index added despite the unreadable salt list: %q", ddl)
		}
	})
}

// If the retained-row count cannot be read, minting refuses rather
// than minting silently: a later retry can still warn, a silent mint
// orphans the retained hashes with no trace.
func TestTrialFraudSaltSingleton_RemintCountFailureRefuses(t *testing.T) {
	app, _ := dashboardMux(t)
	defer app.Cleanup()
	tfDeleteSalt(t, app)

	// First trial-fraud query (the salt read) succeeds and finds no
	// salt; the second (the retained-row count) fails.
	faulty := &sliceMFaultApp{App: app, failQuery: trialFraudCollection, failQueryAt: 2}
	err := ensureTrialFraudSalt(faulty)
	if !errors.Is(err, errInjectedFault) ||
		!strings.Contains(err.Error(), "counting retained trial fraud hashes") {
		t.Fatalf("ensureTrialFraudSalt with a failing retained count = %v, want the wrapped fault", err)
	}
	tfAssertNoSalt(t, app)
}
