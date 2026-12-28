package main

import (
	"testing"

	"github.com/pocketbase/pocketbase/core"
)

func TestHashAPIKey_StoresBcryptAndDeterministicLookup(t *testing.T) {
	key := generateAPIKey()
	hash, lookup, err := hashAPIKey(key)
	if err != nil {
		t.Fatalf("hashAPIKey failed: %v", err)
	}
	if !isBcryptHash(hash) {
		t.Fatalf("expected bcrypt hash, got %q", hash)
	}
	if hash == key {
		t.Fatal("hash must not equal the plaintext key")
	}
	if lookup != apiKeyLookup(key) {
		t.Fatal("lookup must be the deterministic SHA-256 of the key")
	}
}

func TestHashAPIKey_UniqueLookups(t *testing.T) {
	a := generateAPIKey()
	b := generateAPIKey()
	if apiKeyLookup(a) == apiKeyLookup(b) {
		t.Fatal("distinct keys must have distinct lookup hashes")
	}
}

func TestVerifyAPIKey_Bcrypt(t *testing.T) {
	key := generateAPIKey()
	hash, _, err := hashAPIKey(key)
	if err != nil {
		t.Fatalf("hashAPIKey failed: %v", err)
	}
	if !verifyAPIKey(hash, key) {
		t.Fatal("correct key must verify against its bcrypt hash")
	}
	if verifyAPIKey(hash, "wrong-"+key) {
		t.Fatal("wrong key must not verify")
	}
	if verifyAPIKey(hash, "") {
		t.Fatal("empty key must not verify")
	}
}

func TestVerifyAPIKey_LegacyPlaintext(t *testing.T) {
	legacy := "legacy-plaintext-key-0001"
	if isBcryptHash(legacy) {
		t.Fatal("test fixture must be a non-bcrypt plaintext key")
	}
	if !verifyAPIKey(legacy, legacy) {
		t.Fatal("legacy plaintext key must verify (constant-time)")
	}
	if verifyAPIKey(legacy, "other") {
		t.Fatal("mismatched legacy key must not verify")
	}
}

func TestFindTenantByAPIKey_ResolvesHashedTenant(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	seedTenant(t, app, "findhashed00001", "findhashedkey001", "active")

	rec, err := findTenantByAPIKey(app, "findhashedkey001")
	if err != nil {
		t.Fatalf("findTenantByAPIKey should resolve hashed tenant: %v", err)
	}
	if rec.Id != "findhashed00001" {
		t.Errorf("expected tenant findhashed00001, got %s", rec.Id)
	}
}

func TestFindTenantByAPIKey_UnknownKey(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	if rec, err := findTenantByAPIKey(app, "notarealkey00001"); err == nil {
		t.Fatalf("unknown key must not resolve a tenant, got %q", rec.Id)
	}
}

func TestFindTenantByAPIKey_LazilyMigratesLegacyPlaintext(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	// Seed a legacy plaintext tenant directly (bypassing seedTenant's
	// hashing) to simulate a tenant created before api_key hashing.
	col, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection not found: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("id", "legacyplain0001")
	rec.Set("email", "legacyplain0001@example.com")
	rec.Set("phone", "-")
	rec.Set("api_key", "legacyplainkey01")
	rec.Set("status", "active")
	if err := app.Save(rec); err != nil {
		t.Fatalf("failed to seed legacy tenant: %v", err)
	}

	got, err := findTenantByAPIKey(app, "legacyplainkey01")
	if err != nil {
		t.Fatalf("legacy plaintext tenant must authenticate: %v", err)
	}
	if got.Id != "legacyplain0001" {
		t.Errorf("expected tenant legacyplain0001, got %s", got.Id)
	}

	// After the lookup, the row must be upgraded to a bcrypt hash + lookup.
	upgraded, err := app.FindRecordById("tenants", "legacyplain0001")
	if err != nil {
		t.Fatalf("failed to re-read migrated tenant: %v", err)
	}
	if !isBcryptHash(upgraded.GetString("api_key")) {
		t.Errorf("expected migrated bcrypt hash, got %q", upgraded.GetString("api_key"))
	}
	if upgraded.GetString("api_key_lookup") != apiKeyLookup("legacyplainkey01") {
		t.Error("expected api_key_lookup to be set after migration")
	}
}

// TestFindTenantByAPIKey_LookupPresentIsAuthoritative pins the slow-path
// bound: a tenant whose api_key_lookup is populated but does NOT match the
// presented key must never be bcrypt-compared into a match. Before the
// bound, every bogus key fell through to a full tenant scan that ran a
// bcrypt compare against EVERY hashed tenant (unauthenticated CPU
// amplification scaling with tenant count), and a rotated/corrupt row
// whose lookup had moved on still authenticated the old key via its
// stale hash. Only rows with NO lookup (genuine legacy) may take the
// slow path.
func TestFindTenantByAPIKey_LookupPresentIsAuthoritative(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	col, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection not found: %v", err)
	}
	// Hash matches the presented key, but the lookup names a different
	// (rotated) key: the presented key is no longer this tenant's key.
	hash, _, err := hashAPIKey("rotated-away-key-01")
	if err != nil {
		t.Fatalf("hashAPIKey: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("id", "rotatedaway0001")
	rec.Set("email", "rotatedaway0001@example.com")
	rec.Set("phone", "-")
	rec.Set("api_key", hash)
	rec.Set("api_key_lookup", apiKeyLookup("current-key-000001"))
	rec.Set("status", "active")
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed rotated tenant: %v", err)
	}

	if got, err := findTenantByAPIKey(app, "rotated-away-key-01"); err == nil {
		t.Fatalf("key whose lookup no longer matches must not resolve, got tenant %q", got.Id)
	}
}

// TestFindTenantByAPIKey_LegacyHashedWithoutLookupStillResolves is the
// companion: a hashed row with an EMPTY lookup (pre-lookup-column) still
// authenticates via the slow path, so bounding the scan does not strand
// legacy tenants.
func TestFindTenantByAPIKey_LegacyHashedWithoutLookupStillResolves(t *testing.T) {
	resetRateLimiters()
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	col, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection not found: %v", err)
	}
	hash, _, err := hashAPIKey("legacy-hashed-key-1")
	if err != nil {
		t.Fatalf("hashAPIKey: %v", err)
	}
	rec := core.NewRecord(col)
	rec.Set("id", "legacyhashed001")
	rec.Set("email", "legacyhashed001@example.com")
	rec.Set("phone", "-")
	rec.Set("api_key", hash)
	rec.Set("status", "active")
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed legacy hashed tenant: %v", err)
	}

	got, err := findTenantByAPIKey(app, "legacy-hashed-key-1")
	if err != nil {
		t.Fatalf("legacy hashed tenant without lookup must authenticate: %v", err)
	}
	if got.Id != "legacyhashed001" {
		t.Errorf("expected tenant legacyhashed001, got %s", got.Id)
	}
}
