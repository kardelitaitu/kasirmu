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
// dictionary-checked against candidate emails. If the salt row is ever
// lost, retained hashes stop matching — the lock degrades to the
// pre-retention behaviour rather than bricking claims.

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

// ensureTrialFraudHashes creates the fraud-prevention hash collection
// (and its salt row) for deployments that predate erasure retention.
// Idempotent; existing collections get superuser-only rules enforced.
func ensureTrialFraudHashes(app core.App) error {
	if existing, err := app.FindCollectionByNameOrId(trialFraudCollection); err == nil {
		if err := ensureSuperuserOnlyRules(app, existing); err != nil {
			return err
		}
		return ensureTrialFraudSalt(app)
	}
	coll := core.NewBaseCollection(trialFraudCollection)
	coll.Fields.Add(&core.TextField{Name: "hash", Required: true, Pattern: "^[a-f0-9]{64}$", Min: 64, Max: 64})
	coll.Fields.Add(&core.SelectField{Name: "kind", Required: true, Values: []string{"salt", "email", "device", "pair"}, MaxSelect: 1})
	coll.Fields.Add(&core.DateField{Name: "retained_at", Required: true})
	coll.Indexes = append(coll.Indexes,
		"CREATE UNIQUE INDEX idx_trial_fraud_hash ON trial_fraud_hashes (hash)")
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
	return ensureTrialFraudSalt(app)
}

func ensureTrialFraudSalt(app core.App) error {
	if _, err := app.FindFirstRecordByData(trialFraudCollection, "kind", "salt"); err == nil {
		return nil
	}
	coll, err := app.FindCollectionByNameOrId(trialFraudCollection)
	if err != nil {
		return fmt.Errorf("%s collection not found: %w", trialFraudCollection, err)
	}
	raw := make([]byte, 32)
	if _, err := randRead(raw); err != nil {
		return fmt.Errorf("generating trial fraud salt: %w", err)
	}
	rec := core.NewRecord(coll)
	rec.Set("hash", hex.EncodeToString(raw))
	rec.Set("kind", "salt")
	rec.Set("retained_at", time.Now().UTC())
	if err := app.Save(rec); err != nil {
		return fmt.Errorf("saving trial fraud salt: %w", err)
	}
	return nil
}

// trialFraudSalt returns the per-install HMAC key, or "" when the
// collection/salt is absent (retention not provisioned yet).
func trialFraudSalt(app core.App) string {
	row, err := app.FindFirstRecordByData(trialFraudCollection, "kind", "salt")
	if err != nil {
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

// normalizeTrialFraudDevice canonicalizes a device fingerprint for
// hashing. Retention captures raw strings (trial_claims.device_id is the
// unvalidated machine_id from activation) while claim checks query the
// normalizeHardwareFingerprint form, so the bare 64-hex spelling of an
// hw_-prefixed fingerprint must hash identically or the device lock is
// silently lost across spellings.
func normalizeTrialFraudDevice(device string) string {
	device = strings.ToLower(strings.TrimSpace(device))
	if len(device) == 64 {
		bare := true
		for _, c := range device {
			if !((c >= 'a' && c <= 'f') || (c >= '0' && c <= '9')) {
				bare = false
				break
			}
		}
		if bare {
			return "hw_" + device
		}
	}
	return device
}

// trialFraudEntries builds the email/device/pair entries for an erased
// tenant: the normalized email (when present), each distinct normalized
// device, and the (email, device) pair for each device.
func trialFraudEntries(email string, devices []string) []trialFraudEntry {
	entries := []trialFraudEntry{}
	email = normalizeEmail(email)
	if email != "" {
		entries = append(entries, trialFraudEntry{"email", email})
	}
	seen := map[string]bool{}
	for _, device := range devices {
		device = normalizeTrialFraudDevice(device)
		if device == "" || seen[device] {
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
	rec.Set("retained_at", time.Now().UTC())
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
		// nothing rather than failing the erasure.
		log.Printf("trial fraud: %s collection absent, retention skipped", trialFraudCollection)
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
	retained := 0
	for _, e := range trialFraudEntries(email, devices) {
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

// trialFraudBlocked reports whether an erased tenant's retained hashes
// match this claim's email and/or device. Either matching refuses: the
// email already consumed a trial, or the device already did. Absent
// collection/salt (not provisioned) never blocks.
func trialFraudBlocked(app core.App, email, device string) bool {
	salt := trialFraudSalt(app)
	if salt == "" {
		return false
	}
	entries := []trialFraudEntry{}
	email = normalizeEmail(email)
	device = normalizeTrialFraudDevice(device)
	if email != "" {
		entries = append(entries, trialFraudEntry{"email", email})
	}
	if device != "" {
		entries = append(entries, trialFraudEntry{"device", device})
	}
	if email != "" && device != "" {
		entries = append(entries, trialFraudEntry{"pair", email + "|" + device})
	}
	for _, e := range entries {
		if _, err := app.FindFirstRecordByData(trialFraudCollection, "hash", trialFraudHash(salt, e.kind, e.value)); err == nil {
			return true
		}
	}
	return false
}
