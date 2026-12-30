package main

// Trial-abuse retention across tenant erasure (owner ruling 2026-12-26).
//
// Erasing a tenant deletes its trial_registrations and trial_claims rows,
// which used to reset the one-trial-per-device lock: the same email or
// device could claim a fresh trial immediately. The erasure cascade now
// retains salted hashes of the erased email, each claimed device
// fingerprint, and each (email, device) pair in trial_fraud_hashes —
// fraud-prevention retention with no readable PII (hash + kind + date
// only). The /trial claim endpoint and the activation-time trial lock
// consult the hashes and refuse a re-claim with the same
// TRIAL_ALREADY_CLAIMED answer as an ordinary repeat claim.
//
// Hashing is HMAC-SHA-256 keyed by a per-install random salt stored as
// the kind="salt" row of the same collection (superuser-only rules).
// The salt never leaves the server; without it the hashes cannot be
// dictionary-checked against candidate emails. A partial unique index
// keeps the salt a singleton (concurrent minting cannot create
// competing salts), boot dedupes any duplicates a pre-index deployment
// carries, and minting over already-retained rows — the previous salt
// was lost and its hashes are orphaned — logs a loud WARNING with the
// orphaned count. The lock still degrades to the pre-retention
// behaviour rather than bricking claims, but never silently.
//
// The block check (trialFraudBlocked) splits its failure shapes the
// same way: a database error reading the collection, salt, retained
// count, or a retained entry fails closed (the caller answers a
// generic 500 and mints/registers nothing), while a genuinely absent
// collection or salt — boot ensure mints both, so absence at check
// time is an anomaly or an unprovisioned deployment — degrades to
// allow with a loud WARNING distinguishing unprovisioned from
// orphaned retained rows. Degrading there is deliberate: bricking
// every trial because the fraud collection was never provisioned
// would punish legitimate claims for an operator-side gap, whereas a
// database error is transient and retryable, so failing closed costs
// a retry instead of silently resetting the lock.
//
// Email canonicalization (fraud hashing only, never account identity):
// trim + lowercase, strip the +tag on every domain, fold Gmail dots
// and googlemail.com to gmail.com, strip one trailing domain dot.
// Dots on other domains are kept (distinct mailboxes there), and no
// IDN/punycode or unicode normalization is applied — a unicode domain
// and its xn-- spelling hash differently, as do composed/decomposed
// local parts. Rows retained before canonicalization hold the legacy
// spelling's hash; checks dual-check canonical and legacy spellings,
// so the legacy spelling still blocks, but a different spelling of
// that mailbox cannot match the legacy row and only expiry clears it.
//
// Retention expiry: retained rows live two years from retained_at
// (the security-audit retention period), then are purged in bounded
// batches on boot ensure and on the retain path; an expired match
// never blocks even before a purge runs. The salt never expires.

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"log"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

const trialFraudCollection = "trial_fraud_hashes"

// trialFraudRetentionYears is how long a retained hash blocks a
// re-claim: two years from retained_at, matching the security-audit
// log retention period in the privacy policy. After that the row is
// purged and the email/device may claim again.
const trialFraudRetentionYears = 2

// trialFraudPurgeBatch bounds one expiry purge so a large backlog
// cannot stall boot or an erasure; the next ensure/retain continues.
const trialFraudPurgeBatch = 500

// trialFraudNow is the clock seam for retention stamps and expiry.
var trialFraudNow = func() time.Time { return time.Now().UTC() }

// trialFraudCutoff is the expiry boundary: rows retained at or before
// it are expired.
func trialFraudCutoff() time.Time {
	return trialFraudNow().AddDate(-trialFraudRetentionYears, 0, 0)
}

// purgeExpiredTrialFraudHashes deletes up to trialFraudPurgeBatch
// expired retained rows (never the salt) and reports how many.
func purgeExpiredTrialFraudHashes(app core.App) (int, error) {
	// The cutoff is formatted in PocketBase stored-date layout: the
	// filter compares textually, and an RFC3339 T separator would sort
	// after the stored space separator and purge same-day fresh rows.
	rows, err := app.FindRecordsByFilter(trialFraudCollection,
		"kind != {:kind} && retained_at <= {:cutoff}", "+retained_at,+id",
		trialFraudPurgeBatch, 0,
		map[string]any{"kind": "salt", "cutoff": trialFraudCutoff().Format("2006-01-02 15:04:05.000Z")})
	if err != nil {
		if isNoRowsError(err) {
			return 0, nil
		}
		return 0, fmt.Errorf("listing expired trial fraud hashes: %w", err)
	}
	for _, row := range rows {
		if err := app.Delete(row); err != nil {
			return 0, fmt.Errorf("purging expired trial fraud hash: %w", err)
		}
	}
	if len(rows) > 0 {
		log.Printf("trial fraud: purged %d expired retained hash row(s) past the %d-year retention period", len(rows), trialFraudRetentionYears)
	}
	return len(rows), nil
}

// trialFraudSaltIndex is the partial unique index that makes the salt
// a singleton at the database level: at most one kind="salt" row can
// exist, so concurrent minting cannot create competing salts (the hash
// unique index alone allowed any number of distinct salts).
const trialFraudSaltIndex = "idx_trial_fraud_salt_singleton"

const trialFraudSaltIndexDDL = "CREATE UNIQUE INDEX " + trialFraudSaltIndex +
	" ON trial_fraud_hashes (kind) WHERE kind = 'salt'"

// ensureTrialFraudHashes creates the fraud-prevention hash collection
// (and its salt row) for deployments that predate erasure retention.
// Idempotent; existing collections get superuser-only rules enforced.
func ensureTrialFraudHashes(app core.App) error {
	if existing, err := app.FindCollectionByNameOrId(trialFraudCollection); err == nil {
		if err := ensureSuperuserOnlyRules(app, existing); err != nil {
			return err
		}
		if err := ensureTrialFraudSaltSingletonIndex(app, existing); err != nil {
			return err
		}
		if err := ensureTrialFraudSalt(app); err != nil {
			return err
		}
		_, err := purgeExpiredTrialFraudHashes(app)
		return err
	}
	coll := core.NewBaseCollection(trialFraudCollection)
	coll.Fields.Add(&core.TextField{Name: "hash", Required: true, Pattern: "^[a-f0-9]{64}$", Min: 64, Max: 64})
	coll.Fields.Add(&core.SelectField{Name: "kind", Required: true, Values: []string{"salt", "email", "device", "pair"}, MaxSelect: 1})
	coll.Fields.Add(&core.DateField{Name: "retained_at", Required: true})
	coll.Indexes = append(coll.Indexes,
		"CREATE UNIQUE INDEX idx_trial_fraud_hash ON trial_fraud_hashes (hash)",
		trialFraudSaltIndexDDL)
	// Superuser-only: nil rules; "" would be PUBLIC guest access.
	coll.CreateRule = nil
	coll.ListRule = nil
	coll.ViewRule = nil
	coll.UpdateRule = nil
	coll.DeleteRule = nil
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("failed to create %s collection: %w", trialFraudCollection, err)
	}
	log.Println("migrated: created trial_fraud_hashes collection (erasure trial-abuse retention)")
	if err := ensureTrialFraudSalt(app); err != nil {
		return err
	}
	_, err := purgeExpiredTrialFraudHashes(app)
	return err
}

// trialFraudSaltRows lists every salt row in deterministic primary
// order: earliest retained_at first, id as the tie-break. The first row
// is the salt every reader and the dedupe repair agree on, even while
// a legacy deployment still carries duplicates.
func trialFraudSaltRows(app core.App) ([]*core.Record, error) {
	return app.FindRecordsByFilter(trialFraudCollection,
		"kind = {:kind}", "+retained_at,+id", 0, 0,
		map[string]any{"kind": "salt"})
}

// trialFraudSaltRow returns the primary (earliest) salt row, or nil
// when there is none or the read fails. Callers that must distinguish
// "absent" from "unreadable" use trialFraudSaltRows directly.
func trialFraudSaltRow(app core.App) *core.Record {
	rows, err := app.FindRecordsByFilter(trialFraudCollection,
		"kind = {:kind}", "+retained_at,+id", 1, 0,
		map[string]any{"kind": "salt"})
	if err != nil || len(rows) == 0 {
		return nil
	}
	return rows[0]
}

// dedupeTrialFraudSalts removes duplicate salt rows a pre-index
// deployment may carry (the old concurrent-mint race), keeping the
// deterministic earliest. The removal is loud — hashes keyed by a
// removed salt stop matching — but never logs hash values. It must run
// before the singleton index is added, which sqlite would otherwise
// refuse to build over duplicates.
func dedupeTrialFraudSalts(app core.App) error {
	rows, err := trialFraudSaltRows(app)
	if err != nil {
		return fmt.Errorf("listing trial fraud salt rows: %w", err)
	}
	if len(rows) <= 1 {
		return nil
	}
	for _, extra := range rows[1:] {
		if err := app.Delete(extra); err != nil {
			return fmt.Errorf("deleting duplicate trial fraud salt row: %w", err)
		}
	}
	log.Printf("WARNING trial fraud: removed %d duplicate salt row(s) and kept the earliest; retained hashes keyed by a removed salt will no longer match", len(rows)-1)
	return nil
}

// ensureTrialFraudSaltSingletonIndex adds the partial unique index to
// an existing collection that predates it, deduping salts first. Any
// failure aborts the boot ensure: running without the index would
// silently reopen the competing-salts race.
func ensureTrialFraudSaltSingletonIndex(app core.App, coll *core.Collection) error {
	for _, idx := range coll.Indexes {
		if strings.Contains(idx, trialFraudSaltIndex) {
			return nil
		}
	}
	if err := dedupeTrialFraudSalts(app); err != nil {
		return err
	}
	coll.Indexes = append(coll.Indexes, trialFraudSaltIndexDDL)
	if err := app.Save(coll); err != nil {
		return fmt.Errorf("adding trial fraud salt singleton index: %w", err)
	}
	log.Printf("migrated: added %s partial unique index on %s (at most one salt row)", trialFraudSaltIndex, trialFraudCollection)
	return nil
}

func ensureTrialFraudSalt(app core.App) error {
	if trialFraudSaltRow(app) != nil {
		return nil
	}
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		return fmt.Errorf("%s collection not found: %w", trialFraudCollection, err)
	}
	// Retained rows already present mean a previous salt was lost and
	// its hashes are about to be orphaned by the re-mint. Count before
	// minting so the warning cannot be lost, and refuse to mint when
	// the count is unreadable rather than orphaning them silently.
	// Mint-path only, so materializing the retained rows is fine.
	retained, err := app.FindRecordsByFilter(trialFraudCollection,
		"kind != {:kind}", "", 0, 0, map[string]any{"kind": "salt"})
	if err != nil {
		return fmt.Errorf("counting retained trial fraud hashes: %w", err)
	}
	raw := make([]byte, 32)
	if _, err := randRead(raw); err != nil {
		return fmt.Errorf("generating trial fraud salt: %w", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("hash", hex.EncodeToString(raw))
	rec.Set("kind", "salt")
	rec.Set("retained_at", trialFraudNow())
	if err := app.Save(rec); err != nil {
		// Losing the mint race is success: the singleton index refused
		// this row because a concurrent winner's salt now exists, and
		// that winner is the salt every reader will use. Only a save
		// failure with no winner row is a real failure.
		if trialFraudSaltRow(app) != nil {
			return nil
		}
		return fmt.Errorf("saving trial fraud salt: %w", err)
	}
	if len(retained) > 0 {
		log.Printf("WARNING trial fraud: minted a new salt while %d retained hash row(s) already exist; the previous salt was lost and those retained hashes are orphaned and will no longer match", len(retained))
	}
	return nil
}

// trialFraudSalt returns the per-install HMAC key (the earliest salt
// row, deterministically), or "" when the collection/salt is absent
// (retention not provisioned yet).
func trialFraudSalt(app core.App) string {
	row := trialFraudSaltRow(app)
	if row == nil {
		return ""
	}
	return row.GetString("hash")
}

func trialFraudHash(salt, kind, value string) string {
	mac := hmac.New(sha256.New, []byte(salt))
	mac.Write([]byte("kasirmu-trial-fraud-v1|" + kind + "|" + value))
	return hex.EncodeToString(mac.Sum(nil))
}

// trialFraudEntry is one (kind, value) pair to hash for retention or
// to look up when checking a claim against retained hashes.
type trialFraudEntry struct{ kind, value string }

// hasClaimedDevice reports whether any device fingerprint is non-blank.
func hasClaimedDevice(devices []string) bool {
	for _, d := range devices {
		if strings.TrimSpace(d) != "" {
			return true
		}
	}
	return false
}

// canonicalTrialFraudEmail folds an email to the spelling hashed for
// fraud retention: trim + lowercase, +tag stripped on every domain,
// Gmail/googlemail dots removed and domain folded to gmail.com, one
// trailing domain dot stripped. Dots elsewhere are kept. A malformed
// address (no single @ split with non-empty sides, or a local part
// that is only a +tag) is returned lowercased/trimmed unchanged rather
// than folded into a shared bucket. No IDN/punycode conversion and no
// unicode normalization: those spellings hash distinctly.
func stripPlusTag(local string) (string, bool) {
	base, _, tagged := strings.Cut(local, "+")
	if !tagged {
		return local, true
	}
	return base, base != ""
}

func foldGmailDomain(local, domain string) (string, string) {
	if domain == "gmail.com" || domain == "googlemail.com" {
		return strings.ReplaceAll(local, ".", ""), "gmail.com"
	}
	return local, domain
}

func canonicalTrialFraudEmail(email string) string {
	email = normalizeEmail(email)
	local, domain, ok := strings.Cut(email, "@")
	if !ok || local == "" || domain == "" || strings.Contains(domain, "@") {
		return email
	}
	local, ok = stripPlusTag(local)
	if !ok {
		return email
	}
	domain = strings.TrimSuffix(domain, ".")
	local, domain = foldGmailDomain(local, domain)
	if local == "" || domain == "" {
		return email
	}
	return local + "@" + domain
}

// normalizeTrialFraudDevice canonicalizes a device fingerprint for
// hashing and reports whether it is a recognized shape: the 15-char
// hex machine_id, the hw_<64 hex> form, or the bare 64-hex spelling
// of the latter (retention captures raw trial_claims.device_id while
// claim checks query the hw_ form, so both must hash identically).
// Anything else is garbage: it retains no device/pair row and blocks
// nobody, instead of over-retaining a hash of an unvalidated string.
func isLowerHex(v string) bool {
	for _, c := range v {
		if !((c >= 'a' && c <= 'f') || (c >= '0' && c <= '9')) {
			return false
		}
	}
	return len(v) > 0
}

func normalizeTrialFraudDevice(device string) (string, bool) {
	device = strings.ToLower(strings.TrimSpace(device))
	switch {
	case len(device) == 15 && isLowerHex(device):
		return device, true
	case len(device) == 64 && isLowerHex(device):
		return "hw_" + device, true
	case strings.HasPrefix(device, "hw_") && len(device) == 67 && isLowerHex(device[3:]):
		return device, true
	}
	return "", false
}

// trialFraudEntries builds the email/device/pair entries for an erased
// tenant: the canonical email (when present), each distinct valid
// device, and the (email, device) pair for each device. Garbage
// devices contribute nothing; the email row is still retained.
func trialFraudEntries(email string, devices []string) []trialFraudEntry {
	entries := []trialFraudEntry{}
	email = canonicalTrialFraudEmail(email)
	if email != "" {
		entries = append(entries, trialFraudEntry{"email", email})
	}
	seen := map[string]bool{}
	for _, raw := range devices {
		device, ok := normalizeTrialFraudDevice(raw)
		if !ok || seen[device] {
			continue
		}
		seen[device] = true
		entries = append(entries, trialFraudEntry{"device", device})
		if email != "" {
			entries = append(entries, trialFraudEntry{"pair", email + "|" + device})
		}
	}
	return entries
}

// trialFraudCheckEntries builds lookup entries for a claim: canonical
// email/device/pair plus, when the legacy (pre-canonicalization)
// email spelling differs, its email/pair entries, so rows retained
// under the legacy spelling still block that spelling.
func trialFraudCheckEntries(email, device string) []trialFraudEntry {
	canonical := canonicalTrialFraudEmail(email)
	legacy := normalizeEmail(email)
	spellings := []string{canonical}
	if legacy != "" && legacy != canonical {
		spellings = append(spellings, legacy)
	}
	dev, devOK := normalizeTrialFraudDevice(device)
	entries := []trialFraudEntry{}
	for _, spelling := range spellings {
		if spelling != "" {
			entries = append(entries, trialFraudEntry{"email", spelling})
		}
	}
	if devOK {
		entries = append(entries, trialFraudEntry{"device", dev})
		for _, spelling := range spellings {
			if spelling != "" {
				entries = append(entries, trialFraudEntry{"pair", spelling + "|" + dev})
			}
		}
	}
	return entries
}

// retainTrialFraudEntry saves one entry's hash unless it is already
// retained. It reports whether a new row was retained.
func retainTrialFraudEntry(txApp core.App, coll *core.Collection, salt string, e trialFraudEntry) (bool, error) {
	hash := trialFraudHash(salt, e.kind, e.value)
	if _, err := txApp.FindFirstRecordByData(trialFraudCollection, "hash", hash); err == nil {
		return false, nil
	}
	rec := core.NewRecord(coll)
	rec.Set("hash", hash)
	rec.Set("kind", e.kind)
	rec.Set("retained_at", trialFraudNow())
	if err := txApp.Save(rec); err != nil {
		return false, fmt.Errorf("retaining trial fraud hash: %w", err)
	}
	return true, nil
}

// retainTrialFraudHashes records the erased tenant's email/device/pair
// hashes inside the erasure transaction. Devices are the fingerprints
// from its trial_registrations and trial_claims rows, captured by the
// caller before those rows are deleted. Already-retained hashes are
// skipped (unique index). Returns rows retained.
//
// Absent-collection asymmetry, deliberate: erasure is a privacy right
// and must not fail because the fraud collection was never
// provisioned, so a missing collection skips retention (loudly — the
// lock for this erasure is dropped) and the erasure proceeds. A
// present collection with an unusable salt is different: the
// deployment is provisioned, so the failure is infrastructure, and
// rolling the erasure back for a retry preserves both the erasure and
// the lock instead of silently dropping one of them.
func retainTrialFraudHashes(txApp core.App, email string, devices []string) (int, error) {
	// No claimed device = no trial was consumed; retaining the email
	// hash would block a first trial after erasure for a tenant who
	// only ever paid. Retention is trial-abuse prevention, not a
	// general erased-tenant blocklist.
	if !hasClaimedDevice(devices) {
		return 0, nil
	}
	exists, err := erasureCollectionExists(txApp, trialFraudCollection)
	if err != nil {
		return 0, err
	}
	if !exists {
		// Boot ensure creates it; a deployment without it retains
		// nothing rather than failing the erasure (see the asymmetry
		// note above). The dropped lock is loud and counted by kind,
		// with no email or device values in the log.
		logAbsentTrialFraudCollection(email, devices)
		return 0, nil
	}
	if err := ensureTrialFraudSalt(txApp); err != nil {
		return 0, err
	}
	salt := trialFraudSalt(txApp)
	if salt == "" {
		return 0, fmt.Errorf("trial fraud salt unavailable")
	}
	coll, err := txApp.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		return 0, err
	}
	if _, err := purgeExpiredTrialFraudHashes(txApp); err != nil {
		return 0, err
	}
	return retainTrialFraudEntries(txApp, coll, salt, trialFraudEntries(email, devices))
}

func logAbsentTrialFraudCollection(email string, devices []string) {
	counts := map[string]int{}
	entries := trialFraudEntries(email, devices)
	for _, e := range entries {
		counts[e.kind]++
	}
	log.Printf("WARNING trial fraud: %s collection absent, retention skipped and trial lock dropped for this erasure: %d entries not retained (%d email, %d device, %d pair); erasure proceeds because it must not fail on an unprovisioned fraud collection",
		trialFraudCollection, len(entries), counts["email"], counts["device"], counts["pair"])
}

func retainTrialFraudEntries(txApp core.App, coll *core.Collection, salt string, entries []trialFraudEntry) (int, error) {
	retained := 0
	for _, e := range entries {
		added, err := retainTrialFraudEntry(txApp, coll, salt, e)
		if err != nil {
			return retained, err
		}
		if added {
			retained++
		}
	}
	return retained, nil
}

// trialFraudSaltAbsentAllow is the degraded-allow disposition for a
// present collection whose salt row is absent or blank at check time.
// Boot ensure mints the salt, so this is an anomaly: retained rows, if
// any, are orphaned and the lock is degraded; with none, the
// deployment is simply unprovisioned. Either way the claim is allowed
// (degrade rather than brick every trial) with a loud WARNING naming
// the shape and the retained count — never an email, device, or hash.
// A database error counting the retained rows fails closed instead of
// guessing which shape this is.
func trialFraudSaltAbsentAllow(app core.App, reason string) (bool, error) {
	retained, err := app.FindRecordsByFilter(trialFraudCollection,
		"kind != {:kind}", "", 0, 0, map[string]any{"kind": "salt"})
	if err != nil && !isNoRowsError(err) {
		return false, fmt.Errorf("counting retained trial fraud hashes: %w", err)
	}
	if len(retained) > 0 {
		log.Printf("WARNING trial fraud: %s while %d retained hash row(s) exist; those retained hashes are orphaned, the trial lock is degraded, and this claim is allowed", reason, len(retained))
	} else {
		log.Printf("WARNING trial fraud: %s and no retained hash rows exist; retention is unprovisioned and this claim is allowed", reason)
	}
	return false, nil
}

// trialFraudBlocked reports whether an erased tenant's retained hashes
// match this claim's email and/or device. Either matching refuses: the
// email already consumed a trial, or the device already did.
//
// Dispositions: an absent collection or salt allows with a loud
// WARNING (see trialFraudSaltAbsentAllow; no retained rows can exist
// without the collection). Any database error — collection lookup,
// salt read, retained-row count, entry lookup — returns an error so
// callers fail closed with a generic 500 instead of silently
// resetting the lock. No-rows answers are absence, not failure.
func trialFraudBlocked(app core.App, email, device string) (bool, error) {
	exists, err := erasureCollectionExists(app, trialFraudCollection)
	if err != nil {
		return false, err
	}
	if !exists {
		log.Printf("WARNING trial fraud: %s collection absent at trial check; no retained hashes can exist, retention is unprovisioned, and this claim is allowed", trialFraudCollection)
		return false, nil
	}
	saltRows, err := trialFraudSaltRows(app)
	if err != nil && !isNoRowsError(err) {
		return false, fmt.Errorf("reading trial fraud salt: %w", err)
	}
	if len(saltRows) == 0 {
		return trialFraudSaltAbsentAllow(app, "salt row is absent")
	}
	salt := saltRows[0].GetString("hash")
	if strings.TrimSpace(salt) == "" {
		return trialFraudSaltAbsentAllow(app, "salt row has an empty hash")
	}
	for _, e := range trialFraudCheckEntries(email, device) {
		row, err := app.FindFirstRecordByData(trialFraudCollection, "hash", trialFraudHash(salt, e.kind, e.value))
		if err == nil {
			if !row.GetDateTime("retained_at").Time().After(trialFraudCutoff()) {
				// Expired rows never block, purge or no purge; delete
				// opportunistically so the backlog drains on checks too.
				if err := app.Delete(row); err != nil {
					return false, fmt.Errorf("purging expired trial fraud hash: %w", err)
				}
				continue
			}
			return true, nil
		} else if !isNoRowsError(err) {
			return false, fmt.Errorf("checking retained trial fraud hash: %w", err)
		}
	}
	return false, nil
}
