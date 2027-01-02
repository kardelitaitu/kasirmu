package main

import (
	"bytes"
	"crypto"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/x509"
	"encoding/base64"
	"encoding/pem"
	"errors"
	"fmt"
	"log"
	"net"
	"net/http"
	"os"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/apis"
	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

// ── Tests: First-boot collection auto-provisioning ───────────────
//
// ensureCollections imports the embedded pb_schema.json on a fresh
// deployment (empty pb_data) so the license API never starts "healthy"
// with /activate, /renew, and /status failing on missing collections.

func TestEnsureCollections_ImportsOnFreshApp(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	// Precondition: a fresh PocketBase app has only the default system
	// collections — none of the license business collections.
	for _, name := range requiredCollections {
		if _, err := app.FindCollectionByNameOrId(name); err == nil {
			t.Fatalf("precondition failed: %q should not exist on a fresh app", name)
		}
	}

	if err := ensureCollections(app); err != nil {
		t.Fatalf("ensureCollections should import the schema on first boot: %v", err)
	}

	for _, name := range requiredCollections {
		if _, err := app.FindCollectionByNameOrId(name); err != nil {
			t.Errorf("expected %q collection to be auto-created, got: %v", name, err)
		}
	}

	// Schema parity: the embedded schema must carry the email_verified,
	// password_hash, and password_reset_at fields so fresh boots get them
	// (existing volumes get them from the ensure*Field migrations instead).
	tenants, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("tenants collection should exist after import: %v", err)
	}
	if tenants.Fields.GetByName("email_verified") == nil {
		t.Error("expected tenants.email_verified to be in the embedded pb_schema.json")
	}
	if tenants.Fields.GetByName("password_hash") == nil {
		t.Error("expected tenants.password_hash to be in the embedded pb_schema.json")
	}
	if tenants.Fields.GetByName("password_reset_at") == nil {
		t.Error("expected tenants.password_reset_at to be in the embedded pb_schema.json")
	}
}

func TestEnsureCollections_IsIdempotent(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	// First import creates the collections.
	if err := ensureCollections(app); err != nil {
		t.Fatalf("first ensureCollections failed: %v", err)
	}

	// Second call must be a no-op (no error, no duplicate collections).
	if err := ensureCollections(app); err != nil {
		t.Fatalf("second ensureCollections should be a no-op: %v", err)
	}

	for _, name := range requiredCollections {
		if _, err := app.FindCollectionByNameOrId(name); err != nil {
			t.Errorf("expected %q to still exist after second call: %v", name, err)
		}
	}
}

// ── Tests: Rate Limiting ──────────────────────────────────────────

func TestRateLimiter_AllowsThenBlocks(t *testing.T) {
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 3}
	ip := "192.168.1.1"
	for i := 0; i < 3; i++ {
		if !rl.allow(ip) {
			t.Errorf("request %d should be allowed", i+1)
		}
	}
	if rl.allow(ip) {
		t.Error("4th request should be blocked")
	}
}

func TestRateLimiter_RefillsAfterHour(t *testing.T) {
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 3}
	ip := "192.168.1.2"
	for i := 0; i < 3; i++ {
		rl.allow(ip)
	}
	if rl.allow(ip) {
		t.Error("should be blocked after exhausting tokens")
	}
	rl.mu.Lock()
	rl.buckets[ip].lastFill = time.Now().Add(-2 * time.Hour)
	rl.mu.Unlock()
	if !rl.allow(ip) {
		t.Error("should be allowed after refill period")
	}
}

func TestKeyFailureTracker_BlocksAfterLimit(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: time.Hour}
	key := "OZ-TEST-BRUTE"
	for i := 0; i < 3; i++ {
		if kf.isBlockedBool(key) {
			t.Errorf("should not be blocked after %d failures", i)
		}
		kf.recordFailure(key)
	}
	if !kf.isBlockedBool(key) {
		t.Error("should be blocked after 3 failures")
	}
}

func TestKeyFailureTracker_CooldownExpires(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: 1 * time.Millisecond}
	key := "OZ-TEST-COOLDOWN"
	for i := 0; i < 3; i++ {
		kf.recordFailure(key)
	}
	if !kf.isBlockedBool(key) {
		t.Error("should be blocked after 3 failures")
	}
	time.Sleep(10 * time.Millisecond)
	if kf.isBlockedBool(key) {
		t.Error("should not be blocked after cooldown expires")
	}
}

// ── Tests: Expiry ─────────────────────────────────────────────────

func TestCalculateExpiry_Pro(t *testing.T) {
	exp := calculateExpiry("pro")
	diff := exp.Sub(time.Now().UTC().AddDate(1, 0, 0))
	if diff > time.Hour || diff < -time.Hour {
		t.Errorf("pro expiry should be ~1 year, got diff %v", diff)
	}
}

func TestCalculateExpiry_Plus(t *testing.T) {
	exp := calculateExpiry("plus")
	diff := exp.Sub(time.Now().UTC().AddDate(1, 0, 0))
	if diff > time.Hour || diff < -time.Hour {
		t.Errorf("plus expiry should be ~1 year, got diff %v", diff)
	}
}

func TestMaxMachinesForTier_Plus(t *testing.T) {
	if got := maxMachinesForTier("plus"); got != 2 {
		t.Errorf("plus should allow 2 machines, got %d", got)
	}
}

func TestTierQuotas_Plus(t *testing.T) {
	maxStores, maxPOS, allowedTypes := tierQuotas("plus", "")
	if maxStores != 1 {
		t.Errorf("plus max_stores should be 1, got %d", maxStores)
	}
	if maxPOS != 2 {
		t.Errorf("plus max_pos_instances should be 2, got %d", maxPOS)
	}
	for _, want := range []string{"restaurant-pos", "store-pos", "admin", "inventory"} {
		if !slices.Contains(allowedTypes, want) {
			t.Errorf("plus allowed_types should include %q, got %v", want, allowedTypes)
		}
	}
	if slices.Contains(allowedTypes, "kds") {
		t.Errorf("plus must NOT allow kds (Pro+ only), got %v", allowedTypes)
	}
	if slices.Contains(allowedTypes, "warehouse") {
		t.Errorf("plus must NOT allow warehouse (Premium+ only), got %v", allowedTypes)
	}
}

// TestTierQuotas_WarehouseIsPremiumOnly pins the 2026-09-29 owner ruling: the
// warehouse workspace type is issued to Premium and Enterprise alone, the same
// change the website's pricing table publishes. It walks the tiers rather than
// naming Pro, because the failure mode this guards against is a tier quietly
// KEEPING the type — Pro carried it in its catch-all `all` list before the
// ruling, which is exactly how a stale list goes unnoticed.
func TestTierQuotas_WarehouseIsPremiumOnly(t *testing.T) {
	for _, tier := range []string{"free", "plus", "pro"} {
		for _, bundle := range []string{"", "restaurant_starter"} {
			_, _, allowed := tierQuotas(tier, bundle)
			if slices.Contains(allowed, "warehouse") {
				t.Errorf("tier=%q bundle=%q must NOT allow warehouse (Premium+), got %v", tier, bundle, allowed)
			}
		}
	}
	for _, tier := range []string{"premium", "enterprise"} {
		_, _, allowed := tierQuotas(tier, "")
		if !slices.Contains(allowed, "warehouse") {
			t.Errorf("tier=%q must allow warehouse, got %v", tier, allowed)
		}
	}
	// An unknown tier falls through to the free block, which never had it.
	if _, _, allowed := tierQuotas("mystery", ""); slices.Contains(allowed, "warehouse") {
		t.Errorf("an unknown tier must not allow warehouse, got %v", allowed)
	}
}

func TestCalculateExpiry_Free(t *testing.T) {
	exp := calculateExpiry("free")
	diff := exp.Sub(time.Now().UTC().AddDate(100, 0, 0))
	if diff > time.Hour || diff < -time.Hour {
		t.Errorf("free expiry should be ~100 years, got diff %v", diff)
	}
}

func TestCalculateExpiry_Enterprise(t *testing.T) {
	exp := calculateExpiry("enterprise")
	diff := exp.Sub(time.Now().UTC().AddDate(3, 0, 0))
	if diff > time.Hour || diff < -time.Hour {
		t.Errorf("enterprise expiry should be ~3 years, got diff %v", diff)
	}
}

func TestCalculateGraceUntil(t *testing.T) {
	expiresAt := time.Date(2027, 1, 1, 0, 0, 0, 0, time.UTC) // fixed-date: grace arithmetic input
	// The published per-tier table (§B / subscription-tiers.md / pricing row):
	// Free 7, Plus 14, Pro 14, Premium 30, Enterprise 60. Premium and
	// Enterprise were the tiers the old flat-14 window shortchanged.
	cases := []struct {
		tier string
		want time.Time
	}{
		{"free", expiresAt.AddDate(0, 0, 7)},
		{"plus", expiresAt.AddDate(0, 0, 14)},
		{"pro", expiresAt.AddDate(0, 0, 14)},
		{"premium", expiresAt.AddDate(0, 0, 30)},
		{"enterprise", expiresAt.AddDate(0, 0, 60)},
		// Unknown tier keys get the shortest paid window (fail-closed for
		// the tenant's own good — never over-credit).
		{"mystery", expiresAt.AddDate(0, 0, 14)},
	}
	for _, tc := range cases {
		if got := calculateGraceUntil(tc.tier, expiresAt); !got.Equal(tc.want) {
			t.Errorf("calculateGraceUntil(%q) = %v, want %v", tc.tier, got, tc.want)
		}
	}
	if got := offlineGraceDays("mystery"); got != 14 {
		t.Errorf("offlineGraceDays(unknown) = %d, want 14", got)
	}
}

// ── Tests: Signature Round-Trip ───────────────────────────────────

func TestSignAndVerify_RoundTrip(t *testing.T) {
	initPrivateKey(t)

	sub := SubscriptionPayload{
		TenantID: "tenant-roundtrip", TierKey: "pro", Status: "active",
		StartsAt:   time.Now().UTC().Format(time.RFC3339),
		ExpiresAt:  time.Now().UTC().AddDate(1, 0, 0).Format(time.RFC3339),
		GraceUntil: time.Now().UTC().AddDate(1, 0, 14).Format(time.RFC3339),
		IssuedAt:   time.Now().UTC().Format(time.RFC3339),
	}
	payload, sig, err := signSubscription(sub)
	if err != nil {
		t.Fatalf("signing failed: %v", err)
	}
	verifySignature(t, payload, sig)
}

func TestSignAndVerify_TamperedPayload(t *testing.T) {
	initPrivateKey(t)

	sub := SubscriptionPayload{
		TenantID: "tenant-tamper", TierKey: "pro", Status: "active",
		StartsAt:   time.Now().UTC().Format(time.RFC3339),
		ExpiresAt:  time.Now().UTC().AddDate(1, 0, 0).Format(time.RFC3339),
		GraceUntil: time.Now().UTC().AddDate(1, 0, 14).Format(time.RFC3339),
		IssuedAt:   time.Now().UTC().Format(time.RFC3339),
	}
	payload, sig, err := signSubscription(sub)
	if err != nil {
		t.Fatalf("signing failed: %v", err)
	}
	tampered := strings.Replace(payload, `"pro"`, `"enterprise"`, 1)
	if err := verifySignatureHelper(tampered, sig); err == nil {
		t.Error("verification should fail on tampered payload")
	}
}

func verifySignature(t *testing.T, payload, sigBase64 string) {
	t.Helper()
	if err := verifySignatureHelper(payload, sigBase64); err != nil {
		t.Fatalf("signature verification failed: %v", err)
	}
}

func verifySignatureHelper(payload, sigBase64 string) error {
	sig, err := base64.StdEncoding.DecodeString(sigBase64)
	if err != nil {
		return err
	}
	hash := sha256.Sum256([]byte(payload))
	return rsa.VerifyPKCS1v15(&privateKey.PublicKey, crypto.SHA256, hash[:], sig)
}

// ── Tests: API Key Generation ─────────────────────────────────────

func TestGenerateAPIKey_Unique(t *testing.T) {
	keys := make(map[string]bool)
	for i := 0; i < 100; i++ {
		k := generateAPIKey()
		if keys[k] {
			t.Errorf("duplicate API key generated: %s", k)
		}
		keys[k] = true
		if len(k) < 32 {
			t.Errorf("API key too short: %s (%d chars)", k, len(k))
		}
	}
}

// ── Tests: PEM Key Loading ────────────────────────────────────────

func TestLoadRSAKey_PKCS1(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs1DER := x509.MarshalPKCS1PrivateKey(testKey)
	pemBytes := pem.EncodeToMemory(&pem.Block{Type: "RSA PRIVATE KEY", Bytes: pkcs1DER})

	block, _ := pem.Decode(pemBytes)
	if block == nil {
		t.Fatal("should decode PEM block")
	}
	parsed, err := x509.ParsePKCS1PrivateKey(block.Bytes)
	if err != nil {
		t.Fatalf("should parse PKCS1 key: %v", err)
	}
	if parsed == nil {
		t.Fatal("parsed key should not be nil")
	}
}

func TestLoadRSAKey_PKCS8(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, err := x509.MarshalPKCS8PrivateKey(testKey)
	if err != nil {
		t.Fatalf("marshal PKCS8: %v", err)
	}
	pemBytes := pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER})

	block, _ := pem.Decode(pemBytes)
	if block == nil {
		t.Fatal("should decode PEM block")
	}
	parsed, err := x509.ParsePKCS8PrivateKey(block.Bytes)
	if err != nil {
		t.Fatalf("should parse PKCS8 key: %v", err)
	}
	rsaKey, ok := parsed.(*rsa.PrivateKey)
	if !ok {
		t.Fatal("parsed key should be RSA")
	}
	if rsaKey == nil {
		t.Fatal("rsa key should not be nil")
	}
}

// initPrivateKey ensures the package-level privateKey is set for unit tests
// that don't call newTestApp (e.g., signing round-trip tests).
func initPrivateKey(t testing.TB) {
	t.Helper()
	if privateKey == nil {
		key, err := rsa.GenerateKey(rand.Reader, 2048)
		if err != nil {
			t.Fatalf("failed to generate RSA key: %v", err)
		}
		privateKey = key
	}
}

// ── Tests: PEM Normalization ──────────────────────────────────────

func TestNormalizePEM_AlreadyValid(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	original := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	result := normalizePEM(original)
	// normalizePEM trims whitespace, so the result may differ from original
	// but must still decode as valid PEM.
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("already-valid PEM should decode successfully after normalization")
	}
	_, err := x509.ParsePKCS8PrivateKey(block.Bytes)
	if err != nil {
		t.Fatalf("already-valid PEM should parse after normalization: %v", err)
	}
}

func TestNormalizePEM_SingleLine(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	// Strip all newlines to simulate Northflank-style single-line key.
	singleLine := strings.ReplaceAll(valid, "\n", "")

	result := normalizePEM(singleLine)
	if !strings.Contains(result, "-----\n") {
		t.Error("single-line PEM should be re-wrapped with line breaks")
	}

	// The result must be decodable.
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("normalized single-line PEM should decode successfully")
	}
	_, err := x509.ParsePKCS8PrivateKey(block.Bytes)
	if err != nil {
		t.Fatalf("normalized PEM should parse as PKCS8: %v", err)
	}
}

func TestNormalizePEM_LiteralBackslashN(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	// Replace real newlines with literal \n (double-escaped in JSON/YAML env vars).
	literal := strings.ReplaceAll(valid, "\n", "\\n")

	result := normalizePEM(literal)
	if strings.Contains(result, "\\n") {
		t.Error("literal \\n should be converted to real newlines")
	}
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("PEM with literal \\n should decode after normalization")
	}
}

func TestNormalizePEM_SurroundingQuotes(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	quoted := "\"  " + valid + "  \""
	result := normalizePEM(quoted)
	if strings.HasPrefix(result, "\"") {
		t.Error("surrounding quotes should be stripped")
	}
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("quoted PEM should decode after normalization")
	}
}

func TestNormalizePEM_SurroundingWhitespace(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	spaced := "  \n  " + valid + "  \n  "
	result := normalizePEM(spaced)
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("whitespace-padded PEM should decode after normalization")
	}
}

// ── Tests: wrapPEM (raw base64) ───────────────────────────────────

func TestWrapPEM_RawBase64(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	// Extract just the base64 body (strip PEM headers).
	lines := strings.Split(strings.TrimSpace(valid), "\n")
	var rawBase64 strings.Builder
	for _, line := range lines {
		if strings.HasPrefix(line, "-----") {
			continue
		}
		rawBase64.WriteString(line)
	}

	result := normalizePEM(rawBase64.String())
	if !strings.HasPrefix(result, "-----BEGIN PRIVATE KEY-----") {
		t.Error("raw base64 should be wrapped in PKCS#8 PEM envelope")
	}
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("wrapped base64 should produce valid PEM")
	}
}

func TestWrapPEM_StripWhitespace(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	// Extract base64 with embedded newlines (64-char wrapped, no headers).
	lines := strings.Split(strings.TrimSpace(valid), "\n")
	var rawWithNewlines strings.Builder
	for _, line := range lines {
		if strings.HasPrefix(line, "-----") {
			continue
		}
		rawWithNewlines.WriteString(line)
		rawWithNewlines.WriteString("\n")
	}

	result := normalizePEM(rawWithNewlines.String())
	// Result should have exactly 64-char lines (not doubled newlines).
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("base64 with embedded newlines should produce valid PEM")
	}
}

func TestWrapPEM_RSAKeyType(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs1DER := x509.MarshalPKCS1PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "RSA PRIVATE KEY", Bytes: pkcs1DER}))

	// Extract base64 from PKCS1 PEM, wrap in PKCS8 envelope.
	lines := strings.Split(strings.TrimSpace(valid), "\n")
	var rawBase64 strings.Builder
	for _, line := range lines {
		if strings.HasPrefix(line, "-----") {
			continue
		}
		rawBase64.WriteString(line)
	}

	// normalizePEM wraps raw base64 in PKCS8 format by default.
	result := normalizePEM(rawBase64.String())
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("wrapped raw base64 should produce valid PEM")
	}
	// The DER bytes are PKCS1, so ParsePKCS1PrivateKey should succeed
	// regardless of the PEM "PRIVATE KEY" type label.
	parsed, err := x509.ParsePKCS1PrivateKey(block.Bytes)
	if err != nil {
		t.Fatalf("PKCS1 DER should parse with ParsePKCS1PrivateKey: %v", err)
	}
	if parsed == nil {
		t.Fatal("parsed key should not be nil")
	}
}

// ── Tests: Helpers ────────────────────────────────────────────────

func TestStrDefault_NonEmpty(t *testing.T) {
	if strDefault("hello", "world") != "hello" {
		t.Error("strDefault should return s when non-empty")
	}
}

func TestStrDefault_Empty(t *testing.T) {
	if strDefault("", "default") != "default" {
		t.Error("strDefault should return d when s is empty")
	}
}

func TestStrDefault_BothEmpty(t *testing.T) {
	if strDefault("", "") != "" {
		t.Error("strDefault should return empty string when both are empty")
	}
}

func TestGenerateAPIKey_HasPrefix(t *testing.T) {
	k := generateAPIKey()
	if !strings.HasPrefix(k, "oz_") {
		t.Errorf("API key should have 'oz_' prefix, got: %s", k)
	}
}

// ── Tests: Rate Limiter Edge Cases ────────────────────────────────

func TestRateLimiter_IsolatedByIP(t *testing.T) {
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 3}
	ip1 := "192.168.1.1"
	ip2 := "192.168.1.2"

	// Exhaust ip1.
	for i := 0; i < 3; i++ {
		rl.allow(ip1)
	}
	if rl.allow(ip1) {
		t.Error("ip1 should be blocked after exhausting tokens")
	}
	// ip2 should still have full quota.
	for i := 0; i < 3; i++ {
		if !rl.allow(ip2) {
			t.Errorf("ip2 request %d should be allowed (not affected by ip1)", i+1)
		}
	}
}

func TestRateLimiter_DefaultMaxPerHr(t *testing.T) {
	if ipRateLimiter.maxPerHr != 5 {
		t.Errorf("global ipRateLimiter should default to 5 per hour, got %d", ipRateLimiter.maxPerHr)
	}
}

func TestRateLimiter_SweepRemovesExpiredBuckets(t *testing.T) {
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 3}

	// Insert old buckets.
	rl.mu.Lock()
	rl.buckets["10.0.0.1"] = &tokenBucket{tokens: 1, lastFill: time.Now().Add(-3 * time.Hour)}
	rl.buckets["10.0.0.2"] = &tokenBucket{tokens: 2, lastFill: time.Now()} // fresh
	rl.mu.Unlock()

	// Sweep should remove only the expired bucket.
	rl.sweep()

	rl.mu.Lock()
	defer rl.mu.Unlock()
	if _, ok := rl.buckets["10.0.0.1"]; ok {
		t.Error("expired bucket 10.0.0.1 should have been swept")
	}
	if _, ok := rl.buckets["10.0.0.2"]; !ok {
		t.Error("fresh bucket 10.0.0.2 should NOT be swept")
	}
}

func TestRateLimiter_SweepEmpty(t *testing.T) {
	rl := &rateLimiter{buckets: make(map[string]*tokenBucket), maxPerHr: 3}
	rl.sweep() // should not panic on empty map
	if len(rl.buckets) != 0 {
		t.Error("sweeping empty map should leave it empty")
	}
}

func TestKeyFailureTracker_SweepRemovesExpiredEntries(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: time.Hour}

	// Insert a partial failure that's very old.
	kf.mu.Lock()
	kf.failures["old-partial"] = &keyFailures{count: 1, lastAttempt: time.Now().Add(-48 * time.Hour)}
	// Insert a cooldown entry that's past its cooldown.
	kf.failures["cooled-down"] = &keyFailures{
		count: 5, cooldownAt: time.Now().Add(-1 * time.Hour), lastAttempt: time.Now(),
	}
	// Insert a fresh blocked entry (still in cooldown).
	kf.failures["fresh-blocked"] = &keyFailures{
		count: 5, cooldownAt: time.Now().Add(1 * time.Hour), lastAttempt: time.Now(),
	}
	kf.mu.Unlock()

	kf.sweep()

	kf.mu.Lock()
	defer kf.mu.Unlock()
	if _, ok := kf.failures["old-partial"]; ok {
		t.Error("old partial failure should have been swept")
	}
	if _, ok := kf.failures["cooled-down"]; ok {
		t.Error("cooled-down entry should have been swept")
	}
	if _, ok := kf.failures["fresh-blocked"]; !ok {
		t.Error("fresh blocked entry should NOT be swept")
	}
}

func TestKeyFailureTracker_SweepEmpty(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: time.Hour}
	kf.sweep() // should not panic on empty map
	if len(kf.failures) != 0 {
		t.Error("sweeping empty map should leave it empty")
	}
}

// ── Tests: Key Activation Locks ───────────────────────────────────
//
// These tests target the sharded-mutex implementation (Memory-Leak Audit
// fix): `&keyActivationLocks{}` is the zero-value struct (256 sync.Mutex
// shards). The prior unbounded `map[string]*sync.Mutex` field has been
// replaced and these tests no longer initialise it.

func TestActivationLocks_SerialisesSameKey(t *testing.T) {
	kal := &keyActivationLocks{}
	key := "OZ-CONCURRENT"

	unlock1 := kal.lock(key)

	// Try to lock the same key from a goroutine — must block.
	done := make(chan bool, 1)
	go func() {
		unlock2 := kal.lock(key)
		unlock2()
		done <- true
	}()

	// 100ms mirrors TestActivationLocks_ConcurrentSameKeyBlocks grace in handler_test.go — absorbs CI scheduler latency spikes.
	time.Sleep(100 * time.Millisecond)
	select {
	case <-done:
		t.Error("second lock should block until first is released")
	default:
	}

	unlock1()

	// Now the second lock should succeed.
	select {
	case <-done:
		// expected
	case <-time.After(200 * time.Millisecond):
		t.Error("second lock should succeed after first is released")
	}
}

// TestActivationLocks_NoGlobalMutexRegression verifies that locking
// two DIFFERENT keys does not deadlock AND completes promptly (no
// global-mutex regression). Under the sharded-mutex design distinct
// keys can occasionally hash to the same shard (~0.4% per pair across
// 256 buckets) and serialize — but the implementation MUST NOT deadlock
// or hold a global lock. We loop over 100 pairs and assert the wall
// clock stays under a generous bound (5s) — a regression to a single
// global mutex would serialise all 200 lock/unlock pairs and blow past
// this budget on any reasonably-loaded CI runner.
func TestActivationLocks_NoGlobalMutexRegression(t *testing.T) {
	kal := &keyActivationLocks{}
	const pairCount = 100
	const maxWallClock = 5 * time.Second
	start := time.Now()
	for i := 0; i < pairCount; i++ {
		keyA := fmt.Sprintf("KEY-A-%04d", i)
		keyB := fmt.Sprintf("KEY-B-%04d", i)
		unlock1 := kal.lock(keyA)
		unlock2 := kal.lock(keyB)
		unlock1()
		unlock2()
	}
	elapsed := time.Since(start)
	if elapsed > maxWallClock {
		t.Errorf("100 distinct-key lock pairs took %v; expected <%v (regression to global-mutex or serialised hot spot?)",
			elapsed, maxWallClock)
	}
}

// ── Tests: Key Failure Tracker Edge Cases ─────────────────────────

func TestKeyFailureTracker_IsolatedByKey(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: time.Hour}
	key1 := "OZ-KEY-1"
	key2 := "OZ-KEY-2"

	// Exhaust key1.
	for i := 0; i < 3; i++ {
		kf.recordFailure(key1)
	}
	if !kf.isBlockedBool(key1) {
		t.Error("key1 should be blocked after 3 failures")
	}
	// key2 should not be affected.
	if kf.isBlockedBool(key2) {
		t.Error("key2 should not be blocked (isolated from key1)")
	}
}

func TestKeyFailureTracker_PartialFailures(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: time.Hour}
	key := "OZ-PARTIAL"

	// 2 failures should not block.
	kf.recordFailure(key)
	kf.recordFailure(key)
	if kf.isBlockedBool(key) {
		t.Error("should not be blocked after only 2 failures")
	}
	// 3rd failure should block.
	kf.recordFailure(key)
	if !kf.isBlockedBool(key) {
		t.Error("should be blocked after 3rd failure")
	}
}

func TestKeyFailureTracker_PartialDecayAfterTTL(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: time.Hour}
	key := "OZ-DECAY"

	// Record 2 failures.
	kf.recordFailure(key)
	kf.recordFailure(key)
	if kf.isBlockedBool(key) {
		t.Error("should not be blocked after 2 failures")
	}

	// Manually age the lastAttempt past the decay TTL.
	kf.mu.Lock()
	kf.failures[key].lastAttempt = time.Now().Add(-2 * time.Hour)
	kf.mu.Unlock()

	// After TTL expires, the counter should reset, and the key should NOT be blocked.
	if kf.isBlockedBool(key) {
		t.Error("should not be blocked after partial failures decay")
	}

	// The entry should still exist but with count reset to 0.
	kf.mu.Lock()
	f, ok := kf.failures[key]
	kf.mu.Unlock()
	if !ok {
		t.Error("entry should still exist after decay (counter reset, not deleted)")
	}
	if f.count != 0 {
		t.Errorf("counter should be reset to 0 after decay, got %d", f.count)
	}

	// Fresh failures should count from 0 (not from 2).
	kf.recordFailure(key)
	kf.recordFailure(key)
	if kf.isBlockedBool(key) {
		t.Error("should not be blocked after 2 fresh failures post-decay")
	}
	kf.recordFailure(key)
	if !kf.isBlockedBool(key) {
		t.Error("should be blocked after 3 fresh failures post-decay")
	}
}

func TestKeyFailureTracker_CleanupAfterCooldown(t *testing.T) {
	kf := &keyFailureTracker{failures: make(map[string]*keyFailures), maxAttempts: 3, cooldown: 100 * time.Millisecond}
	key := "OZ-CLEANUP"

	for i := 0; i < 3; i++ {
		kf.recordFailure(key)
	}
	if !kf.isBlockedBool(key) {
		t.Error("should be blocked after 3 failures")
	}

	time.Sleep(150 * time.Millisecond)

	// After cooldown, the entry should be cleaned up on next check.
	if kf.isBlockedBool(key) {
		t.Error("should not be blocked after cooldown expires")
	}
	// New failures should start fresh.
	kf.recordFailure(key)
	if kf.isBlockedBool(key) {
		t.Error("should not be blocked after single fresh failure")
	}
}

// ── Tests: Expiry Edge Cases ──────────────────────────────────────

func TestCalculateExpiry_Premium(t *testing.T) {
	exp := calculateExpiry("premium")
	diff := exp.Sub(time.Now().UTC().AddDate(1, 0, 0))
	if diff > time.Hour || diff < -time.Hour {
		t.Errorf("premium expiry should be ~1 year, got diff %v", diff)
	}
}

func TestCalculateExpiry_Unknown(t *testing.T) {
	exp := calculateExpiry("unknown-tier")
	diff := exp.Sub(time.Now().UTC().AddDate(1, 0, 0))
	if diff > time.Hour || diff < -time.Hour {
		t.Errorf("unknown tier should default to ~1 year, got diff %v", diff)
	}
}

func TestCalculateExpiry_SameLength(t *testing.T) {
	pro := calculateExpiry("pro")
	premium := calculateExpiry("premium")
	diff := pro.Sub(premium)
	if diff > time.Hour || diff < -time.Hour {
		t.Errorf("pro and premium should have same expiry, got diff %v", diff)
	}
}

// ── Tests: safePrefix ─────────────────────────────────────────────

func TestSafePrefix_Short(t *testing.T) {
	result := safePrefix("hello", 10)
	if result != "hello" {
		t.Errorf("short string should be returned as-is, got %q", result)
	}
}

func TestSafePrefix_Truncated(t *testing.T) {
	result := safePrefix("hello world this is long", 10)
	if len(result) > 10 {
		t.Errorf("truncated string should be at most 10 chars, got %d", len(result))
	}
}

func TestSafePrefix_WithNewlines(t *testing.T) {
	result := safePrefix("line1\nline2\nline3", 20)
	if strings.Contains(result, "\n") {
		t.Error("newlines should be escaped to \\n")
	}
	if !strings.Contains(result, "\\n") {
		t.Error("newlines should be replaced with literal \\n")
	}
}

func TestSafePrefix_Zero(t *testing.T) {
	result := safePrefix("test", 0)
	if result != "" {
		t.Errorf("zero-length prefix should be empty, got %q", result)
	}
}

func TestSafePrefix_Empty(t *testing.T) {
	result := safePrefix("", 10)
	if result != "" {
		t.Errorf("empty input should return empty, got %q", result)
	}
}

// safePrefix is the log-sanitizing twin of the mask.go helpers: its
// contract is "escaping non-printable chars for safe inclusion in log
// messages", and callers interpolate admin-supplied reason text and the
// license-key env value through it. Escaping only LF left CR (terminal
// line overwrite), the U+2028/U+2029 line/paragraph separators (Zl/Zp,
// which log viewers can break lines on), Cf format runes such as the
// bidi override U+202E and zero-width space U+200B (which can reorder
// or hide rendered log text), and other controls verbatim -- the same
// class maskLicenseKey/maskEmail were hardened against. Byte-wise
// truncation could also split a multi-byte rune and emit invalid UTF-8,
// and a raw invalid byte passed through untouched.
func TestSafePrefix_EscapesNonGraphicRunes(t *testing.T) {
	in := "a\rb\u2028c\u2029d\u202ee\u200bf\tg\x1bh\ni"
	want := `a\rb?c?d?e?f?g?h\ni`
	if got := safePrefix(in, 100); got != want {
		t.Errorf("safePrefix non-graphic = %q, want %q", got, want)
	}
}

func TestSafePrefix_InvalidUTF8AndRuneBoundary(t *testing.T) {
	if got, want := safePrefix("a\xffb", 100), "a?b"; got != want {
		t.Errorf("safePrefix invalid UTF-8 = %q, want %q", got, want)
	}
	// Truncation is a byte budget but must not split a rune: the
	// 2-byte e-acute does not fit in the remaining 1 byte.
	if got, want := safePrefix("ab\u00e9cd", 3), "ab"; got != want {
		t.Errorf("safePrefix split rune = %q, want %q", got, want)
	}
	if got, want := safePrefix("ab\u00e9", 4), "ab\u00e9"; got != want {
		t.Errorf("safePrefix whole rune = %q, want %q", got, want)
	}
	if got := safePrefix("\u00e9", 1); got != "" {
		t.Errorf("safePrefix first rune over budget = %q, want empty", got)
	}
	if got := safePrefix("hello", -1); got != "" {
		t.Errorf("safePrefix negative budget = %q, want empty", got)
	}
}

// ── Tests: normalizePEM Edge Cases ────────────────────────────────

func TestNormalizePEM_EmptyInput(t *testing.T) {
	result := normalizePEM("")
	// Empty input after trimming still contains no PEM markers,
	// so it hits the raw-base64 wrapping path (wrapping empty base64 is harmless).
	if !strings.HasPrefix(result, "-----BEGIN") {
		t.Errorf("empty input should be wrapped as PEM, got %q", result)
	}
}

func TestNormalizePEM_NoMarkersAtAll(t *testing.T) {
	result := normalizePEM("just some random text")
	// Should return the text unchanged since it's not valid PEM and not base64-ish.
	// It will hit the "raw base64" path and wrap it.
	if !strings.HasPrefix(result, "-----BEGIN PRIVATE KEY-----") {
		t.Error("unrecognized input should be wrapped as raw base64")
	}
}

func TestNormalizePEM_OnlyBeginMarker(t *testing.T) {
	result := normalizePEM("-----BEGIN PRIVATE KEY-----somebase64")
	// Missing END marker — should return as-is (can't parse).
	if !strings.Contains(result, "-----BEGIN PRIVATE KEY-----") {
		t.Error("partial PEM with only BEGIN should be preserved")
	}
}

func TestNormalizePEM_OnlyEndMarker(t *testing.T) {
	result := normalizePEM("somebase64-----END PRIVATE KEY-----")
	// END marker is present but BEGIN is not, so the function can't
	// determine the envelope type and returns the input unchanged.
	if strings.HasPrefix(result, "-----BEGIN") {
		t.Error("input with only END marker should NOT be wrapped (ambiguous)")
	}
	if !strings.Contains(result, "-----END PRIVATE KEY-----") {
		t.Error("input with only END marker should be preserved")
	}
}

func TestNormalizePEM_CRLFLineEndings(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	crlf := strings.ReplaceAll(valid, "\n", "\r\n")
	result := normalizePEM(crlf)

	// normalizePEM checks for "-----\r\n" and returns as-is if found.
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("CRLF PEM should decode after normalization")
	}
}

func TestNormalizePEM_SingleQuotes(t *testing.T) {
	testKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	pkcs8DER, _ := x509.MarshalPKCS8PrivateKey(testKey)
	valid := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	quoted := "'  " + valid + "  '"
	result := normalizePEM(quoted)
	block, _ := pem.Decode([]byte(result))
	if block == nil {
		t.Fatal("single-quoted PEM should decode after normalization")
	}
}

// ── Tests: generateAPIKey Edge Cases ──────────────────────────────

func TestGenerateAPIKey_Format(t *testing.T) {
	k := generateAPIKey()
	// Should be "oz_" prefix + 64 hex chars (32 bytes).
	if len(k) != 67 {
		t.Errorf("API key should be 67 chars (oz_ + 64 hex), got %d: %s", len(k), k)
	}
	if !strings.HasPrefix(k, "oz_") {
		t.Errorf("API key should have oz_ prefix, got: %s", k)
	}
	// The hex part should only contain hex characters.
	hexPart := strings.TrimPrefix(k, "oz_")
	for _, c := range hexPart {
		if !((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f')) {
			t.Errorf("API key hex part should be lowercase hex, got char %c in %s", c, k)
		}
	}
}

func TestGenerateAPIKey_ManyUniqueness(t *testing.T) {
	keys := make(map[string]bool)
	for i := 0; i < 1000; i++ {
		k := generateAPIKey()
		if keys[k] {
			t.Fatalf("duplicate API key generated after %d iterations: %s", i, k)
		}
		keys[k] = true
	}
}

// ── Tests: signSubscription Edge Cases ────────────────────────────

func TestSignSubscription_EmptyTier(t *testing.T) {
	initPrivateKey(t)

	sub := SubscriptionPayload{
		TenantID: "tenant-empty-tier", TierKey: "", Status: "active",
	}
	payload, sig, err := signSubscription(sub)
	if err != nil {
		t.Fatalf("signing with empty tier should succeed: %v", err)
	}
	verifySignature(t, payload, sig)
}

func TestSignSubscription_MinimalFields(t *testing.T) {
	initPrivateKey(t)

	sub := SubscriptionPayload{
		TenantID: "tenant-minimal", TierKey: "free", Status: "active",
	}
	payload, sig, err := signSubscription(sub)
	if err != nil {
		t.Fatalf("signing with minimal fields should succeed: %v", err)
	}
	verifySignature(t, payload, sig)
}

func TestSignSubscription_DifferentTiersProduceDifferentSignatures(t *testing.T) {
	initPrivateKey(t)

	sub1 := SubscriptionPayload{TenantID: "t1", TierKey: "pro", Status: "active"}
	sub2 := SubscriptionPayload{TenantID: "t1", TierKey: "enterprise", Status: "active"}

	p1, s1, _ := signSubscription(sub1)
	p2, s2, _ := signSubscription(sub2)

	if s1 == s2 {
		t.Error("different tiers should produce different signatures")
	}
	if p1 == p2 {
		t.Error("different tiers should produce different payloads")
	}
}

// ── Tests: normalizePEM (remaining branches) ─────────────────────

func TestNormalizePEM_EndMarkerBeforeHeader(t *testing.T) {
	// END marker appears before the header closes — edge case that returns raw.
	result := normalizePEM("-----END PRIVATE KEY----------BEGIN PRIVATE KEY-----base64")
	// "-----END" appears at start, "-----BEGIN" at position 31. The search for
	// "-----BEGIN " would find the BEGIN marker, but endMarker would be 0
	// which is < headerClose, so it returns raw.
	if !strings.Contains(result, "-----END") {
		t.Error("malformed PEM with END before BEGIN should be preserved")
	}
}

func TestNormalizePEM_EndMarkerWithoutClosingDashes(t *testing.T) {
	// "-----END PRIVATE KEY" without the final "-----".
	result := normalizePEM("-----BEGIN PRIVATE KEY-----base64data-----END PRIVATE KEY")
	// footerClose will be -1 (no closing -----), returns raw.
	if !strings.Contains(result, "-----END PRIVATE KEY") {
		t.Error("PEM with incomplete END marker should be preserved")
	}
}

func TestNormalizePEM_BeginMarkerWithoutClosingDashes(t *testing.T) {
	// BEGIN marker present but the type section never closes with "-----"
	// anywhere in the string (no "-----" appears at all after the type name).
	result := normalizePEM("-----BEGIN PRIVATE KEY")
	// headerClose is -1 (no "-----" found in afterType), returns raw.
	if !strings.Contains(result, "-----BEGIN PRIVATE KEY") {
		t.Error("PEM with incomplete BEGIN header should be preserved")
	}
}

// ── Tests: jsonMarshal ────────────────────────────────────────────

func TestJsonMarshal_Simple(t *testing.T) {
	data, err := jsonMarshal(map[string]string{"key": "value"})
	if err != nil {
		t.Fatalf("jsonMarshal should not error: %v", err)
	}
	if string(data) != `{"key":"value"}` {
		t.Errorf("unexpected json output: %s", string(data))
	}
}

func TestJsonMarshal_Error(t *testing.T) {
	_, err := jsonMarshal(make(chan int)) // channels can't be marshaled
	if err == nil {
		t.Error("jsonMarshal should error on unmarshalable type")
	}
}

// TestEnsureEmailVerifiedField_MigratesExistingCollection simulates a
// deployment that predates the field: the tenants collection exists
// WITHOUT email_verified, and the migration must add it (idempotently)
// without touching other fields.
func TestEnsureEmailVerifiedField_MigratesExistingCollection(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	tenants := core.NewBaseCollection("tenants")
	tenants.Fields.Add(
		&core.EmailField{Name: "email", Required: true},
		&core.SelectField{Name: "status", Required: true, Values: []string{"active", "suspended", "revoked"}},
	)
	if err := app.Save(tenants); err != nil {
		t.Fatalf("failed to create tenants collection: %v", err)
	}
	if tenants.Fields.GetByName("email_verified") != nil {
		t.Fatal("precondition failed: tenants should not have email_verified yet")
	}

	if err := ensureEmailVerifiedField(app); err != nil {
		t.Fatalf("ensureEmailVerifiedField failed: %v", err)
	}
	after, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("find tenants after migration: %v", err)
	}
	field := after.Fields.GetByName("email_verified")
	if field == nil {
		t.Fatal("expected email_verified field to be added by the migration")
	}
	if field.Type() != core.FieldTypeBool {
		t.Errorf("expected a bool field, got %q", field.Type())
	}

	// Idempotent: a second run must be a no-op.
	if err := ensureEmailVerifiedField(app); err != nil {
		t.Fatalf("second ensureEmailVerifiedField should be a no-op: %v", err)
	}
}

// TestEnsureRegionField_MigratesAndBackfills simulates a deployment that
// predates ADR #59's residency field: the tenants collection exists WITHOUT
// region, and a tenant row already exists. The migration must add the field,
// backfill the existing row to `global` (PocketBase does not apply a
// select default to existing rows), and be idempotent on a second run.
func TestEnsureRegionField_MigratesAndBackfills(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	tenants := core.NewBaseCollection("tenants")
	tenants.Fields.Add(
		&core.EmailField{Name: "email", Required: true},
		&core.SelectField{Name: "status", Required: true, Values: []string{"active", "suspended", "revoked"}},
	)
	if err := app.Save(tenants); err != nil {
		t.Fatalf("failed to create tenants collection: %v", err)
	}
	if tenants.Fields.GetByName("region") != nil {
		t.Fatal("precondition failed: tenants should not have region yet")
	}

	// A tenant that predates the field. Its region must end up global: no
	// other region has ever existed, so that is the honest value rather than
	// a guess.
	pre := core.NewRecord(tenants)
	pre.Set("email", "pre-region@example.com")
	pre.Set("status", "active")
	if err := app.Save(pre); err != nil {
		t.Fatalf("failed to seed pre-migration tenant: %v", err)
	}

	if err := ensureRegionField(app); err != nil {
		t.Fatalf("ensureRegionField failed: %v", err)
	}
	after, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("find tenants after migration: %v", err)
	}
	field := after.Fields.GetByName("region")
	if field == nil {
		t.Fatal("expected region field to be added by the migration")
	}
	if field.Type() != core.FieldTypeSelect {
		t.Errorf("expected a select field, got %q", field.Type())
	}

	// The backfill is the half that matters: an added-but-empty column would
	// leave existing tenants with no region at all.
	backfilled, err := app.FindRecordById("tenants", pre.Id)
	if err != nil {
		t.Fatalf("find backfilled tenant: %v", err)
	}
	if got := backfilled.GetString("region"); got != regionGlobal {
		t.Errorf("region after backfill = %q, want %q", got, regionGlobal)
	}

	// Idempotent: a second run must not error and must not change the value.
	if err := ensureRegionField(app); err != nil {
		t.Fatalf("second ensureRegionField should be a no-op: %v", err)
	}
	again, err := app.FindRecordById("tenants", pre.Id)
	if err != nil {
		t.Fatalf("find tenant after second migration: %v", err)
	}
	if got := again.GetString("region"); got != regionGlobal {
		t.Errorf("region after second run = %q, want %q", got, regionGlobal)
	}
}

// TestEnsureRegionField_RejectsAnUnknownRegion pins the field's closed set:
// the schema must not accept a region the core vocabulary does not know.
// ADR #59 §Q2 chose a closed, code-checked set precisely so a second spelling
// of one region cannot exist — a select that accepted anything would undo it.
func TestEnsureRegionField_RejectsAnUnknownRegion(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	tenants := core.NewBaseCollection("tenants")
	tenants.Fields.Add(
		&core.EmailField{Name: "email", Required: true},
		&core.SelectField{Name: "status", Required: true, Values: []string{"active", "suspended", "revoked"}},
	)
	if err := app.Save(tenants); err != nil {
		t.Fatalf("failed to create tenants collection: %v", err)
	}
	if err := ensureRegionField(app); err != nil {
		t.Fatalf("ensureRegionField failed: %v", err)
	}
	after, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("find tenants after migration: %v", err)
	}

	rec := core.NewRecord(after)
	rec.Set("email", "bad-region@example.com")
	rec.Set("status", "active")
	rec.Set("region", "eu")
	if err := app.Save(rec); err == nil {
		t.Fatal("expected the region select to reject a value outside the closed set")
	}
}

// ── Tests: boot seams extracted from main ─────────────────────────
//
// main itself is three log.Fatal calls around parseLicensePrivateKey,
// verifyBootConfig, and licenseServeHandler. These tests pin the seams:
// every key refusal, every env gate wired in order, and a full fresh-
// volume boot through the exact OnServe handler production binds.

func TestParseLicensePrivateKey_Refusals(t *testing.T) {
	ecKey, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatalf("generate EC key: %v", err)
	}
	ecDER, err := x509.MarshalPKCS8PrivateKey(ecKey)
	if err != nil {
		t.Fatalf("marshal EC key: %v", err)
	}

	cases := []struct {
		name    string
		input   string
		wantErr string
	}{
		{"missing env", "", "OZ_LICENSE_PRIVATE_KEY environment variable is required"},
		{"undecodable pem", "-----BEGIN PRIVATE KEY-----\n!!!not-base64!!!\n-----END PRIVATE KEY-----", "failed to decode PEM block from OZ_LICENSE_PRIVATE_KEY"},
		{"garbage der", string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: []byte{1, 2, 3}})), "failed to parse RSA private key (PKCS1:"},
		{"non-rsa pkcs8", string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: ecDER})), "key is not an RSA private key"},
	}
	for _, tc := range cases {
		key, err := parseLicensePrivateKey(tc.input)
		if err == nil {
			t.Errorf("%s: expected refusal, got key %v", tc.name, key)
			continue
		}
		if key != nil {
			t.Errorf("%s: refused parse must not return a key", tc.name)
		}
		if !strings.Contains(err.Error(), tc.wantErr) {
			t.Errorf("%s: error = %q, want it to contain %q", tc.name, err, tc.wantErr)
		}
	}
}

func TestParseLicensePrivateKey_AcceptsPKCS1PKCS8AndEnvMangling(t *testing.T) {
	orig, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("generate RSA key: %v", err)
	}
	pkcs8DER, err := x509.MarshalPKCS8PrivateKey(orig)
	if err != nil {
		t.Fatalf("marshal PKCS8: %v", err)
	}
	pkcs8PEM := string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: pkcs8DER}))

	variants := map[string]string{
		"pkcs1":          string(pem.EncodeToMemory(&pem.Block{Type: "RSA PRIVATE KEY", Bytes: x509.MarshalPKCS1PrivateKey(orig)})),
		"pkcs8":          pkcs8PEM,
		"single line":    strings.ReplaceAll(pkcs8PEM, "\n", ""),
		"literal slashn": strings.ReplaceAll(pkcs8PEM, "\n", "\\n"),
		"quoted":         "\"" + pkcs8PEM + "\"",
	}
	for name, input := range variants {
		key, err := parseLicensePrivateKey(input)
		if err != nil {
			t.Errorf("%s: boot key parse refused a valid key: %v", name, err)
			continue
		}
		if key.N.Cmp(orig.N) != 0 || key.D.Cmp(orig.D) != 0 {
			t.Errorf("%s: parsed key does not match the generated key", name)
		}
	}
}

// setBootEnv pins every env var verifyBootConfig reads to a bootable
// baseline, then applies the case's overrides.
func setBootEnv(t *testing.T, overrides map[string]string) {
	t.Helper()
	baseline := map[string]string{
		"OZ_SMTP_HOST":          "",
		"OZ_SMTP_PORT":          "",
		"OZ_SMTP_USER":          "",
		"OZ_SMTP_PASSWORD":      "",
		"OZ_SMTP_FROM":          "",
		"PADDLE_ENABLED":        "false",
		"PADDLE_WEBHOOK_SECRET": "",
		"PADDLE_PRICE_TIERS":    "",
		"MIDTRANS_SERVER_KEY":   "",
		"MIDTRANS_PRICE_TIERS":  "",
		"OZ_PRODUCTION":         "",
		"OZ_WEB_SESSION_TTL":    "",
		"OZ_ADMIN_KEY":          "",
		"LICENSE_CLIENTIP_MODE": "",
		"LICENSE_TRUSTED_HOPS":  "",
	}
	for k, v := range baseline {
		t.Setenv(k, v)
	}
	for k, v := range overrides {
		t.Setenv(k, v)
	}
}

func TestVerifyBootConfig_EveryGateWiredInOrder(t *testing.T) {
	strongAdminKey := "aB3$xY9!qW7#eR5&tY2*uI8(oP4)sD6fG"

	cases := []struct {
		name      string
		overrides map[string]string
		wantErr   string // "" means boot may proceed
	}{
		{"declared-disabled baseline boots", nil, ""},
		// Paddle refusal wins over a simultaneously-invalid client-IP
		// config: the gate order is part of the boot contract.
		{"paddle enabled without secret", map[string]string{
			"PADDLE_ENABLED": "true", "LICENSE_TRUSTED_HOPS": "garbage",
		}, "PADDLE_WEBHOOK_SECRET is required"},
		{"paddle disabled but malformed tiers still refuse", map[string]string{
			"PADDLE_PRICE_TIERS": "pro_123:pro:year",
		}, "PADDLE_PRICE_TIERS"},
		{"midtrans key without tiers", map[string]string{
			"MIDTRANS_SERVER_KEY": "SB-Mid-server-test",
		}, "MIDTRANS_PRICE_TIERS is required"},
		{"production web session ttl typo", map[string]string{
			"OZ_PRODUCTION": "1", "OZ_WEB_SESSION_TTL": "tomorrow",
			"OZ_ADMIN_KEY": strongAdminKey,
		}, "invalid OZ_WEB_SESSION_TTL"},
		{"production weak admin key", map[string]string{
			"OZ_PRODUCTION": "1", "OZ_ADMIN_KEY": "short",
		}, "OZ_ADMIN_KEY must be at least"},
		{"production low-variety admin key", map[string]string{
			"OZ_PRODUCTION": "1", "OZ_ADMIN_KEY": strings.Repeat("ab", 20),
		}, "OZ_ADMIN_KEY has too little variety"},
		{"client-ip mode typo", map[string]string{
			"LICENSE_CLIENTIP_MODE": "xff2",
		}, "LICENSE_CLIENTIP_MODE"},
		{"trusted hops garbage", map[string]string{
			"LICENSE_TRUSTED_HOPS": "two",
		}, "LICENSE_TRUSTED_HOPS"},
		{"production fully configured boots", map[string]string{
			"OZ_PRODUCTION": "1", "OZ_ADMIN_KEY": strongAdminKey,
			"OZ_WEB_SESSION_TTL": "24h", "LICENSE_TRUSTED_HOPS": "2",
		}, ""},
	}
	for _, tc := range cases {
		setBootEnv(t, tc.overrides)
		err := verifyBootConfig()
		if tc.wantErr == "" {
			if err != nil {
				t.Errorf("%s: expected boot to proceed, got %v", tc.name, err)
			}
			continue
		}
		if err == nil {
			t.Errorf("%s: expected boot refusal containing %q, got nil", tc.name, tc.wantErr)
		} else if !strings.Contains(err.Error(), tc.wantErr) {
			t.Errorf("%s: error = %q, want it to contain %q", tc.name, err, tc.wantErr)
		}
	}
}

func TestVerifyBootConfig_SMTPGateIsFirstAndRefuses(t *testing.T) {
	// A relay that permanently rejects the sender (550 on MAIL FROM)
	// must refuse boot through the composed gate, not just in isolation.
	addr, _ := runSMTPServer(t, nil, true, testTLSCertPtr(t))
	host, port, err := net.SplitHostPort(addr)
	if err != nil {
		t.Fatalf("split host/port: %v", err)
	}
	setBootEnv(t, map[string]string{
		"OZ_SMTP_HOST": host, "OZ_SMTP_PORT": port,
		"OZ_SMTP_FROM": "unverified@example.com",
		// Also invalid, but later in the order: SMTP must win.
		"PADDLE_ENABLED": "true",
	})
	err = verifyBootConfig()
	if err == nil || !strings.Contains(err.Error(), "permanent rejection") {
		t.Fatalf("expected SMTP permanent-rejection boot refusal, got %v", err)
	}
}

// bootLicenseApp binds the production OnServe handler to a fresh test
// app and triggers it exactly as PocketBase would at serve time.
func bootLicenseApp(t *testing.T, app *tests.TestApp) (*core.ServeEvent, http.Handler) {
	t.Helper()
	router, err := apis.NewRouter(app)
	if err != nil {
		t.Fatalf("create router: %v", err)
	}
	se := &core.ServeEvent{App: app, Router: router, Server: &http.Server{}}
	if err := app.OnServe().Trigger(se, func(e *core.ServeEvent) error { return nil }); err != nil {
		t.Fatalf("production OnServe handler refused boot: %v", err)
	}
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("build mux: %v", err)
	}
	return se, mux
}

func TestLicenseServeHandler_BootsFreshVolumeAndMountsRoutes(t *testing.T) {
	initPrivateKey(t)
	resetRateLimiters()
	t.Setenv("LICENSE_CLIENTIP_MODE", "xff")
	t.Setenv("LICENSE_TRUSTED_HOPS", "2")
	t.Setenv("OZ_ADMIN_KEY", "boot-test-admin-key-0123456789")

	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("create test app: %v", err)
	}
	t.Cleanup(func() {
		resetRateLimiters()
		app.Cleanup()
	})
	app.OnServe().BindFunc(licenseServeHandler(app))

	se, mux := bootLicenseApp(t, app)

	// HTTP hardening landed on the server PocketBase will serve with.
	if se.Server.ReadHeaderTimeout != licenseReadHeaderTimeout ||
		se.Server.IdleTimeout != licenseIdleTimeout ||
		se.Server.MaxHeaderBytes != licenseMaxHeaderBytes {
		t.Errorf("server not hardened: headerTimeout=%v idle=%v maxHeader=%d",
			se.Server.ReadHeaderTimeout, se.Server.IdleTimeout, se.Server.MaxHeaderBytes)
	}

	assertBootCollectionsAndFields(t, app)
	assertBootGenericAPILocked(t, app)

	// Trusted-proxy seeding for the client-IP collapse middleware.
	if got := app.Settings().TrustedProxy.Headers; len(got) != 1 || got[0] != "X-Forwarded-For" {
		t.Errorf("TrustedProxy.Headers = %v, want [X-Forwarded-For]", got)
	}

	assertBootRoutesMounted(t, mux)

	// Restart on the same volume: the handler is idempotent — second
	// boot neither errors nor reopens the generic API.
	_, mux2 := bootLicenseApp(t, app)
	if rec := doJSON(mux2, http.MethodGet, "/", "", ""); rec.Code != http.StatusMovedPermanently {
		t.Errorf("second boot GET / = %d, want 301", rec.Code)
	}
}

// assertBootCollectionsAndFields pins fresh-volume schema creation.
func assertBootCollectionsAndFields(t *testing.T, app *tests.TestApp) {
	t.Helper()
	// Fresh volume: embedded schema imported and every programmatic
	// boot collection created by the same handler.
	for _, name := range append(slices.Clone(requiredCollections),
		"enterprise_approvals", "tenant_region_events", "release_channels",
		"trial_fraud_hashes", "build_integrity_reports",
		"build_integrity_alert_state", "midtrans_checkout_intents",
		"tenant_identities", "identity_events", "password_rotation_state") {
		if _, err := app.FindCollectionByNameOrId(name); err != nil {
			t.Errorf("collection %q missing after boot: %v", name, err)
		}
	}

	// Migration fields exist on the imported collections.
	fieldChecks := map[string][]string{
		"tenants":         {"api_key_lookup", "region", "email_verified", "password_hash", "password_reset_at"},
		"license_keys":    {"is_trial", "midtrans_sub_id", "payment_provider", "bundle_id", "addons"},
		"subscriptions":   {"midtrans_order_id", "payment_provider", "bundle_id", "paused_at", "paused_until", "feature_grants"},
		"tenant_machines": {"hardware_fingerprint"},
	}
	for collName, fields := range fieldChecks {
		coll, err := app.FindCollectionByNameOrId(collName)
		if err != nil {
			t.Fatalf("find %s: %v", collName, err)
		}
		for _, f := range fields {
			if coll.Fields.GetByName(f) == nil {
				t.Errorf("%s.%s missing after boot migrations", collName, f)
			}
		}
	}
}

// assertBootGenericAPILocked pins the generic-API lock sweep.
func assertBootGenericAPILocked(t *testing.T, app *tests.TestApp) {
	t.Helper()
	// Generic-API lock sweep ran last: no non-system collection is
	// reachable through PocketBase's generic records API, and the
	// default publicly-registerable users collection is gone.
	colls, err := app.FindAllCollections()
	if err != nil {
		t.Fatalf("list collections: %v", err)
	}
	for _, coll := range colls {
		if coll.System {
			continue
		}
		// The default users collection is deleted when empty and
		// locked (nil rules, checked below) when it holds records —
		// the test app seeds demo users, so either outcome is correct
		// here; public rules are not.
		if coll.ListRule != nil || coll.ViewRule != nil || coll.CreateRule != nil ||
			coll.UpdateRule != nil || coll.DeleteRule != nil {
			t.Errorf("collection %q has non-superuser API rules after boot", coll.Name)
		}
	}
}

// assertBootRoutesMounted pins mounted routes and their gates.
func assertBootRoutesMounted(t *testing.T, mux http.Handler) {
	t.Helper()
	// Routes are mounted (not 404) and their gates answer: root
	// redirects to the admin UI, CRL is public, status/admin refuse
	// unauthenticated callers.
	if rec := doJSON(mux, http.MethodGet, "/", "", ""); rec.Code != http.StatusMovedPermanently ||
		rec.Header().Get("Location") != "/_/" {
		t.Errorf("GET / = %d Location=%q, want 301 to /_/", rec.Code, rec.Header().Get("Location"))
	}
	if rec := doJSON(mux, http.MethodGet, "/api/v1/license/crl", "", ""); rec.Code == http.StatusNotFound {
		t.Error("GET /api/v1/license/crl not mounted")
	}
	if rec := doJSON(mux, http.MethodPost, "/api/v1/license/status", "", "{}"); rec.Code == http.StatusNotFound || rec.Code == http.StatusOK {
		t.Errorf("unauthenticated POST /api/v1/license/status = %d, want a refusal", rec.Code)
	}
	if rec := doJSON(mux, http.MethodGet, "/api/v1/admin/health", "", ""); rec.Code != http.StatusUnauthorized {
		t.Errorf("unauthenticated GET /api/v1/admin/health = %d, want 401", rec.Code)
	}
	if rec := doJSON(mux, http.MethodGet, "/api/v1/admin/health", "Bearer boot-test-admin-key-0123456789", ""); rec.Code != http.StatusOK {
		t.Errorf("admin-key GET /api/v1/admin/health = %d, want 200: %s", rec.Code, rec.Body.String())
	}
}

func TestLicenseServeHandler_RefusesBootOnBrokenEmbeddedSchema(t *testing.T) {
	resetRateLimiters()
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("create test app: %v", err)
	}
	t.Cleanup(func() {
		resetRateLimiters()
		app.Cleanup()
	})

	orig := pbSchemaJSON
	pbSchemaJSON = []byte("{not json")
	t.Cleanup(func() { pbSchemaJSON = orig })

	app.OnServe().BindFunc(licenseServeHandler(app))
	router, err := apis.NewRouter(app)
	if err != nil {
		t.Fatalf("create router: %v", err)
	}
	se := &core.ServeEvent{App: app, Router: router, Server: &http.Server{}}
	err = app.OnServe().Trigger(se, func(e *core.ServeEvent) error { return nil })
	if err == nil || !strings.Contains(err.Error(), "failed to auto-import pb_schema.json") {
		t.Fatalf("broken embedded schema must refuse boot, got %v", err)
	}

	// Fail closed: routes after the migration block never mounted, so
	// the license API cannot answer against a half-provisioned volume.
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("build mux: %v", err)
	}
	if rec := doJSON(mux, http.MethodGet, "/api/v1/license/crl", "", ""); rec.Code != http.StatusNotFound {
		t.Errorf("CRL after refused boot = %d, want 404 (routes must not mount)", rec.Code)
	}
}

// ── Tests: wave-3 slice L — boot seams, legacy migrations, corruption ──
//
// The remainder after the boot-seam extraction was the per-migration
// refusal arms: a legacy volume missing each field, a missing
// collection, and a save that fails mid-migration. These tests drive
// those arms behaviourally — pre-feature collection fixtures, missing
// collections, and SQLite triggers that abort the schema write the way
// a corrupt volume would — plus the roster seams (migration order,
// warn-only vs fail-closed, scheduler launch) and the route auth
// matrix the production handler mounts.

func captureMainLog(t *testing.T) *bytes.Buffer {
	t.Helper()
	var buf bytes.Buffer
	log.SetOutput(&buf)
	t.Cleanup(func() { log.SetOutput(os.Stderr) })
	return &buf
}

// stubBootSchedulers replaces the daily scanners with recorders so a
// boot test pins the launch roster without leaking real daily loops.
func stubBootSchedulers(t *testing.T) chan string {
	t.Helper()
	launched := make(chan string, len(bootSchedulers))
	orig := bootSchedulers
	stubbed := make([]bootScheduler, 0, len(orig))
	for _, scheduler := range orig {
		name := scheduler.name
		stubbed = append(stubbed, bootScheduler{name, func(core.App) { launched <- name }})
	}
	bootSchedulers = stubbed
	t.Cleanup(func() { bootSchedulers = orig })
	return launched
}

func drainSchedulerLaunches(t *testing.T, launched chan string, want int) []string {
	t.Helper()
	names := make([]string, 0, want)
	for len(names) < want {
		select {
		case name := <-launched:
			names = append(names, name)
		case <-time.After(5 * time.Second):
			t.Fatalf("only %d/%d boot schedulers launched: %v", len(names), want, names)
		}
	}
	slices.Sort(names)
	return names
}

func newMainTestApp(t *testing.T) *tests.TestApp {
	t.Helper()
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("create test app: %v", err)
	}
	t.Cleanup(app.Cleanup)
	return app
}

func saveMainCollection(t *testing.T, app core.App, coll *core.Collection) *core.Collection {
	t.Helper()
	if err := app.Save(coll); err != nil {
		t.Fatalf("save collection %s: %v", coll.Name, err)
	}
	return coll
}

func mainField(t *testing.T, app core.App, collName, fieldName string) core.Field {
	t.Helper()
	coll, err := app.FindCollectionByNameOrId(collName)
	if err != nil {
		t.Fatalf("find %s: %v", collName, err)
	}
	field := coll.Fields.GetByName(fieldName)
	if field == nil {
		t.Fatalf("%s.%s missing after migration", collName, fieldName)
	}
	return field
}

// corruptCollectionWrites installs a trigger aborting the named
// _collections write (UPDATE, INSERT, or DELETE) — the schema-write
// failure a corrupt volume presents mid-migration.
func corruptCollectionWrites(t *testing.T, app core.App, op string) {
	t.Helper()
	stmt := fmt.Sprintf(
		"CREATE TRIGGER slice_l_corrupt BEFORE %s ON _collections BEGIN SELECT RAISE(ABORT, 'slice-l corrupt'); END", op)
	if _, err := app.DB().NewQuery(stmt).Execute(); err != nil {
		t.Fatalf("install corruption trigger: %v", err)
	}
}

func TestConfigureLicenseApp_RefusalsAndBinding(t *testing.T) {
	resetRateLimiters()
	origKey := privateKey
	t.Cleanup(func() { privateKey = origKey; resetRateLimiters() })
	privateKey = nil
	app := newMainTestApp(t)

	setBootEnv(t, nil)
	if err := configureLicenseApp(app, ""); err == nil ||
		!strings.Contains(err.Error(), "OZ_LICENSE_PRIVATE_KEY environment variable is required") {
		t.Fatalf("missing key must refuse configure, got %v", err)
	}
	if privateKey != nil {
		t.Fatal("refused key load must not install a private key")
	}

	key, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	keyPEM := string(pem.EncodeToMemory(&pem.Block{
		Type: "RSA PRIVATE KEY", Bytes: x509.MarshalPKCS1PrivateKey(key)}))
	setBootEnv(t, map[string]string{"PADDLE_ENABLED": "true"})
	if err := configureLicenseApp(app, keyPEM); err == nil ||
		!strings.Contains(err.Error(), "PADDLE_WEBHOOK_SECRET is required") {
		t.Fatalf("invalid boot config must refuse configure, got %v", err)
	}

	setBootEnv(t, nil)
	launched := stubBootSchedulers(t)
	if err := configureLicenseApp(app, keyPEM); err != nil {
		t.Fatalf("valid key + bootable config must configure: %v", err)
	}
	if privateKey == nil || privateKey.N.Cmp(key.N) != 0 {
		t.Fatal("configure must install the parsed signing key")
	}
	// The bound handler is the production serve handler: triggering it
	// boots the fresh volume and mounts the root redirect.
	_, mux := bootLicenseApp(t, app)
	if rec := doJSON(mux, http.MethodGet, "/", "", ""); rec.Code != http.StatusMovedPermanently {
		t.Errorf("configured app GET / = %d, want 301", rec.Code)
	}
	if got := drainSchedulerLaunches(t, launched, 4); !slices.Equal(got,
		[]string{"auto-resume", "build-integrity", "password-rotation", "trial-email"}) {
		t.Errorf("schedulers launched = %v, want the four daily scanners", got)
	}
}

func TestBootMigrationRostersAndFirstRefusal(t *testing.T) {
	app := newMainTestApp(t)
	names := func(migrations []bootMigration) []string {
		out := make([]string, 0, len(migrations))
		for _, m := range migrations {
			out = append(out, m.name)
		}
		return out
	}
	wantMigrations := []string{
		"collections", "api-key-lookup-field", "region-field",
		"email-verified-field", "password-hash-field",
		"password-reset-at-field", "is-trial-field", "midtrans-fields",
		"payment-provider-field", "manual-payment-provider",
		"bundle-id-field", "trial-registrations", "trial-claims",
		"trial-fraud-hashes", "pause-fields", "enterprise-approvals",
		"tenant-region-events", "release-channels",
		"build-integrity-reports", "build-integrity-alert-state",
		"addons-field", "feature-grants-field",
		"hardware-fingerprint-field", "midtrans-checkout-intents",
	}
	if got := names(bootMigrations(app)); !slices.Equal(got, wantMigrations) {
		t.Errorf("boot migration roster/order drifted:\n got %v\nwant %v", got, wantMigrations)
	}
	if got := names(identityBootMigrations(app)); !slices.Equal(got,
		[]string{"tenant-identities", "identity-events"}) {
		t.Errorf("identity migrations = %v", got)
	}
	if got := names(warnOnlyBootMigrations(app)); !slices.Equal(got,
		[]string{"trial-email-log", "password-rotation-state"}) {
		t.Errorf("warn-only migrations = %v", got)
	}
	schedulerNames := make([]string, 0, len(bootSchedulers))
	for _, s := range bootSchedulers {
		schedulerNames = append(schedulerNames, s.name)
	}
	if !slices.Equal(schedulerNames,
		[]string{"trial-email", "auto-resume", "password-rotation", "build-integrity"}) {
		t.Errorf("boot scheduler roster = %v", schedulerNames)
	}

	// First refusal wins, is wrapped with the migration name, and
	// later migrations never run.
	sentinel := errors.New("sentinel refusal")
	ran := []string{}
	err := runBootMigrations([]bootMigration{
		{"first", func() error { ran = append(ran, "first"); return nil }},
		{"broken", func() error { ran = append(ran, "broken"); return sentinel }},
		{"never", func() error { ran = append(ran, "never"); return nil }},
	})
	if !errors.Is(err, sentinel) || !strings.Contains(err.Error(), "boot migration broken") {
		t.Errorf("runBootMigrations error = %v, want wrapped sentinel naming the migration", err)
	}
	if !slices.Equal(ran, []string{"first", "broken"}) {
		t.Errorf("migrations after the refusal ran: %v", ran)
	}
	if err := runBootMigrations(nil); err != nil {
		t.Errorf("empty migration list must succeed, got %v", err)
	}
}

func TestLicenseServeHandler_WarnOnlyFailureStillBoots(t *testing.T) {
	initPrivateKey(t)
	resetRateLimiters()
	t.Cleanup(resetRateLimiters)
	launched := stubBootSchedulers(t)
	origWarn := warnOnlyBootMigrations
	t.Cleanup(func() { warnOnlyBootMigrations = origWarn })
	secondRan := false
	warnOnlyBootMigrations = func(core.App) []bootMigration {
		return []bootMigration{
			{"broken-background", func() error { return errors.New("background table corrupt") }},
			{"healthy-background", func() error { secondRan = true; return nil }},
		}
	}
	logs := captureMainLog(t)
	app := newMainTestApp(t)
	app.OnServe().BindFunc(licenseServeHandler(app))
	_, mux := bootLicenseApp(t, app)
	if !secondRan {
		t.Error("a warn-only failure must not stop the next warn-only migration")
	}
	if !strings.Contains(logs.String(), "warning: boot migration broken-background failed") {
		t.Errorf("warn-only failure not logged as a warning:\n%s", logs.String())
	}
	if rec := doJSON(mux, http.MethodGet, "/api/v1/license/crl", "", ""); rec.Code != http.StatusOK {
		t.Errorf("CRL after warn-only failure = %d, want 200 (boot proceeds)", rec.Code)
	}
	drainSchedulerLaunches(t, launched, 4)
}

func TestLicenseServeHandler_SeedSettingsFailureStillBoots(t *testing.T) {
	initPrivateKey(t)
	resetRateLimiters()
	t.Cleanup(resetRateLimiters)
	launched := stubBootSchedulers(t)
	app := newMainTestApp(t)
	// Corrupt volume: the settings table is gone, so seeding the
	// trusted-proxy headers cannot persist. Boot must log and proceed
	// (the client-IP middleware still collapses XFF per request).
	if _, err := app.DB().NewQuery("DROP TABLE _params").Execute(); err != nil {
		t.Fatalf("drop _params: %v", err)
	}
	logs := captureMainLog(t)
	app.OnServe().BindFunc(licenseServeHandler(app))
	_, mux := bootLicenseApp(t, app)
	if !strings.Contains(logs.String(), "failed to seed TrustedProxy settings") {
		t.Errorf("seed failure not logged:\n%s", logs.String())
	}
	if rec := doJSON(mux, http.MethodGet, "/", "", ""); rec.Code != http.StatusMovedPermanently {
		t.Errorf("GET / after seed failure = %d, want 301 (boot proceeds)", rec.Code)
	}
	drainSchedulerLaunches(t, launched, 4)
}

func TestLicenseServeHandler_RouteAuthMatrix(t *testing.T) {
	initPrivateKey(t)
	resetRateLimiters()
	t.Cleanup(resetRateLimiters)
	stubBootSchedulers(t)
	t.Setenv("OZ_ADMIN_KEY", "boot-test-admin-key-0123456789")
	app := newMainTestApp(t)
	app.OnServe().BindFunc(licenseServeHandler(app))
	_, mux := bootLicenseApp(t, app)

	adminRoutes := []struct{ method, path string }{
		{http.MethodGet, "/api/v1/admin/tenants"},
		{http.MethodGet, "/api/v1/admin/tenants/abc"},
		{http.MethodPatch, "/api/v1/admin/tenants/abc"},
		{http.MethodPost, "/api/v1/admin/tenants/abc/region"},
		{http.MethodGet, "/api/v1/admin/release-channels/stable/pins"},
		{http.MethodPost, "/api/v1/admin/release-channels/stable/pins"},
		{http.MethodPost, "/api/v1/admin/tenants/abc/activate"},
		{http.MethodPost, "/api/v1/admin/tenants/abc/renew"},
		{http.MethodPost, "/api/v1/admin/tenants/abc/revoke"},
		{http.MethodPost, "/api/v1/admin/tenants/abc/tier-override"},
		{http.MethodPost, "/api/v1/admin/tenants/abc/grant-subscription"},
		{http.MethodPost, "/api/v1/admin/subscriptions/abc/feature-grants"},
		{http.MethodPost, "/api/v1/admin/tenants/abc/devices/d1/revoke"},
		{http.MethodDelete, "/api/v1/admin/tenants/abc"},
		{http.MethodGet, "/api/v1/admin/health"},
		{http.MethodGet, "/api/v1/admin/stats"},
		{http.MethodPost, "/api/v1/admin/enterprise-codes"},
		{http.MethodGet, "/api/v1/admin/enterprise-codes"},
		{http.MethodPost, "/api/v1/admin/license-addons"},
		{http.MethodDelete, "/api/v1/admin/license-addons"},
		{http.MethodGet, "/api/v1/admin/license-addons"},
	}
	for _, route := range adminRoutes {
		resetRateLimiters() // admin auth failures share a per-IP budget
		if rec := doJSON(mux, route.method, route.path, "", "{}"); rec.Code != http.StatusUnauthorized {
			t.Errorf("unauthenticated %s %s = %d, want 401 (mounted + admin-gated): %s",
				route.method, route.path, rec.Code, rec.Body.String())
		}
	}

	sessionRoutes := []struct{ method, path string }{
		{http.MethodGet, "/api/v1/web/me"},
		{http.MethodGet, "/api/v1/web/session"},
		{http.MethodGet, "/api/v1/web/usage"},
		{http.MethodGet, "/api/v1/web/devices"},
		{http.MethodGet, "/api/v1/web/identities"},
		{http.MethodDelete, "/api/v1/web/identities/abc"},
		{http.MethodPost, "/api/v1/web/devices/abc/revoke"},
		{http.MethodPost, "/api/v1/web/subscription/resume"},
		{http.MethodPost, "/api/v1/web/subscription/pause"},
		{http.MethodPost, "/api/v1/web/set-password"},
		{http.MethodPost, "/api/v1/web/exchange-issue"},
		{http.MethodPost, "/api/v1/license/pause"},
		{http.MethodPost, "/api/v1/license/resume"},
		{http.MethodPost, "/api/v1/license/status"},
	}
	for _, route := range sessionRoutes {
		resetRateLimiters()
		if rec := doJSON(mux, route.method, route.path, "", "{}"); rec.Code != http.StatusUnauthorized {
			t.Errorf("unauthenticated %s %s = %d, want 401 (mounted + session/api-key gated): %s",
				route.method, route.path, rec.Code, rec.Body.String())
		}
	}

	if rec := doJSON(mux, http.MethodGet, "/api/v1/license/crl", "", ""); rec.Code != http.StatusOK {
		t.Errorf("public CRL = %d, want 200", rec.Code)
	}
	if rec := doJSON(mux, http.MethodGet, "/api/v1/no-such-route", "", ""); rec.Code != http.StatusNotFound {
		t.Errorf("unknown route = %d, want 404 (matrix 401s are real mounts, not a catch-all)", rec.Code)
	}
}

// TestEnsureLegacyFields_MigratePreFeatureCollections simulates a
// volume that predates every field migration: minimal collections,
// existing rows, then the ensures in boot order. Each field must land
// with its type/constraints, backfills must repair existing rows, and
// a second run must be a clean no-op.
func TestEnsureLegacyFields_MigratePreFeatureCollections(t *testing.T) {
	app := newMainTestApp(t)

	tenant, keyRec, subRec := seedLegacyCollections(t, app)

	ensures := legacyFieldEnsures()
	for _, ensure := range ensures {
		if err := ensure.run(app); err != nil {
			t.Fatalf("ensure %s on legacy volume: %v", ensure.name, err)
		}
	}

	assertLegacyFieldTypes(t, app)
	assertLegacyPaymentProviderFields(t, app)
	assertLegacyBackfills(t, app, keyRec, subRec)
	assertLegacyLookupIndex(t, app, tenant)

	// Idempotent: the whole sequence again, values unchanged.
	for _, ensure := range ensures {
		if err := ensure.run(app); err != nil {
			t.Fatalf("second ensure %s must be a no-op: %v", ensure.name, err)
		}
	}
	field, _ := mainField(t, app, "license_keys", "payment_provider").(*core.SelectField)
	if len(field.Values) != 3 {
		t.Errorf("payment_provider values after second run = %v, want no duplicate manual", field.Values)
	}
	gotKey, _ := app.FindRecordById("license_keys", keyRec.Id)
	if got := gotKey.GetString("payment_provider"); got != "manual" {
		t.Errorf("second run rewrote payment_provider to %q, want manual preserved", got)
	}
}

// seedLegacyCollections creates pre-feature collections with rows.
func seedLegacyCollections(t *testing.T, app *tests.TestApp) (tenant, keyRec, subRec *core.Record) {
	t.Helper()
	tenants := core.NewBaseCollection("tenants")
	tenants.Fields.Add(
		&core.EmailField{Name: "email", Required: true},
		&core.SelectField{Name: "status", Required: true, Values: []string{"active", "suspended"}},
	)
	saveMainCollection(t, app, tenants)
	tenant = core.NewRecord(tenants)
	tenant.Set("email", "legacy@example.com")
	tenant.Set("status", "active")
	if err := app.Save(tenant); err != nil {
		t.Fatalf("seed tenant: %v", err)
	}

	licenseKeys := core.NewBaseCollection("license_keys")
	licenseKeys.Fields.Add(
		&core.TextField{Name: "key", Required: true},
		// Partial Midtrans migration: only one of the pair landed.
		&core.TextField{Name: "midtrans_sub_id", Max: 100},
	)
	saveMainCollection(t, app, licenseKeys)
	keyRec = core.NewRecord(licenseKeys)
	keyRec.Set("key", "LEGACY-KEY")
	if err := app.Save(keyRec); err != nil {
		t.Fatalf("seed license key: %v", err)
	}

	subs := core.NewBaseCollection("subscriptions")
	subs.Fields.Add(&core.SelectField{Name: "status", Required: true,
		Values: []string{"active", "expired", "grace_period"}})
	saveMainCollection(t, app, subs)
	subRec = core.NewRecord(subs)
	subRec.Set("status", "active")
	if err := app.Save(subRec); err != nil {
		t.Fatalf("seed subscription: %v", err)
	}

	machines := core.NewBaseCollection("tenant_machines")
	machines.Fields.Add(&core.TextField{Name: "machine_id"})
	saveMainCollection(t, app, machines)
	return tenant, keyRec, subRec
}

// legacyFieldEnsure is one boot field migration.
type legacyFieldEnsure struct {
	name string
	run  func(core.App) error
}

// legacyFieldEnsures lists the field migrations in boot order.
func legacyFieldEnsures() []legacyFieldEnsure {
	return []legacyFieldEnsure{
		{"api_key_lookup", ensureAPIKeyLookupField},
		{"password_hash", ensurePasswordHashField},
		{"password_reset_at", ensurePasswordResetAtField},
		{"is_trial", ensureIsTrialField},
		{"midtrans", ensureMidtransFields},
		{"payment_provider", ensurePaymentProviderField},
		{"manual", ensureManualPaymentProvider},
		{"bundle_id", ensureBundleIDField},
		{"addons", ensureAddonsField},
		{"pause", ensurePauseFields},
		{"hardware_fingerprint", ensureTenantMachinesHardwareFingerprint},
	}
}

// assertLegacyFieldTypes pins migrated field types/visibility.
func assertLegacyFieldTypes(t *testing.T, app *tests.TestApp) {
	t.Helper()
	if f := mainField(t, app, "tenants", "api_key_lookup"); f.Type() != core.FieldTypeText || !f.GetHidden() {
		t.Errorf("api_key_lookup = type %q hidden %v, want hidden text", f.Type(), f.GetHidden())
	}
	if f := mainField(t, app, "tenants", "password_hash"); !f.GetHidden() {
		t.Error("password_hash must be hidden")
	}
	if f := mainField(t, app, "tenants", "password_reset_at"); f.Type() != core.FieldTypeDate {
		t.Errorf("password_reset_at type = %q, want date", f.Type())
	}
	if f := mainField(t, app, "license_keys", "is_trial"); f.Type() != core.FieldTypeBool {
		t.Errorf("is_trial type = %q, want bool", f.Type())
	}
	mainField(t, app, "license_keys", "midtrans_order_id")
	mainField(t, app, "subscriptions", "midtrans_sub_id")
	mainField(t, app, "subscriptions", "midtrans_order_id")
	mainField(t, app, "license_keys", "bundle_id")
	mainField(t, app, "subscriptions", "bundle_id")
	mainField(t, app, "license_keys", "addons")
	if f := mainField(t, app, "tenant_machines", "hardware_fingerprint"); f.Type() != core.FieldTypeText {
		t.Errorf("hardware_fingerprint type = %q, want text", f.Type())
	}
}

// assertLegacyPaymentProviderFields pins payment_provider/status selects.
func assertLegacyPaymentProviderFields(t *testing.T, app *tests.TestApp) {
	t.Helper()
	for _, collName := range []string{"license_keys", "subscriptions"} {
		field, ok := mainField(t, app, collName, "payment_provider").(*core.SelectField)
		if !ok {
			t.Fatalf("%s.payment_provider is not a select field", collName)
		}
		if !slices.Equal(field.Values, []string{"paddle", "midtrans", "manual"}) {
			t.Errorf("%s.payment_provider values = %v, want [paddle midtrans manual]", collName, field.Values)
		}
	}
	statusField, ok := mainField(t, app, "subscriptions", "status").(*core.SelectField)
	if !ok || !slices.Contains(statusField.Values, "paused") {
		t.Errorf("subscriptions.status values = %v, want paused added", statusField)
	}
	mainField(t, app, "subscriptions", "paused_at")
	mainField(t, app, "subscriptions", "paused_until")
}

// assertLegacyBackfills pins backfilled rows and widened selects.
func assertLegacyBackfills(t *testing.T, app *tests.TestApp, keyRec, subRec *core.Record) {
	t.Helper()
	// Backfills repaired the pre-feature rows.
	gotKey, err := app.FindRecordById("license_keys", keyRec.Id)
	if err != nil {
		t.Fatalf("reload license key: %v", err)
	}
	if got := gotKey.GetString("payment_provider"); got != "paddle" {
		t.Errorf("legacy license key payment_provider = %q, want backfilled paddle", got)
	}
	gotSub, err := app.FindRecordById("subscriptions", subRec.Id)
	if err != nil {
		t.Fatalf("reload subscription: %v", err)
	}
	if got := gotSub.GetString("payment_provider"); got != "paddle" {
		t.Errorf("legacy subscription payment_provider = %q, want backfilled paddle", got)
	}
	// The widened selects accept the new values.
	gotKey.Set("payment_provider", "manual")
	gotKey.Set("is_trial", true)
	if err := app.Save(gotKey); err != nil {
		t.Errorf("manual grant value must save after widening: %v", err)
	}
	gotSub.Set("status", "paused")
	gotSub.Set("paused_at", time.Now().UTC())
	if err := app.Save(gotSub); err != nil {
		t.Errorf("paused status must save after widening: %v", err)
	}
}

// assertLegacyLookupIndex pins the api_key_lookup partial unique index.
func assertLegacyLookupIndex(t *testing.T, app *tests.TestApp, tenant *core.Record) {
	t.Helper()
	// The api_key_lookup partial unique index: duplicates refuse,
	// empty lookups (unmigrated rows) coexist.
	gotTenant, err := app.FindRecordById("tenants", tenant.Id)
	if err != nil {
		t.Fatalf("reload tenant: %v", err)
	}
	gotTenant.Set("api_key_lookup", "lookup-dup")
	if err := app.Save(gotTenant); err != nil {
		t.Fatalf("set api_key_lookup: %v", err)
	}
	tenantsAfter, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("find tenants: %v", err)
	}
	dup := core.NewRecord(tenantsAfter)
	dup.Set("email", "dup@example.com")
	dup.Set("status", "active")
	dup.Set("api_key_lookup", "lookup-dup")
	if err := app.Save(dup); err == nil {
		t.Error("duplicate api_key_lookup must refuse (unique partial index)")
	}
	emptyLookup := core.NewRecord(tenantsAfter)
	emptyLookup.Set("email", "empty-lookup@example.com")
	emptyLookup.Set("status", "active")
	if err := app.Save(emptyLookup); err != nil {
		t.Errorf("empty api_key_lookup must coexist (partial index): %v", err)
	}
}

func TestEnsureManualAndPause_RefuseCorruptFieldTypes(t *testing.T) {
	app := newMainTestApp(t)
	for _, name := range []string{"license_keys", "subscriptions"} {
		coll := core.NewBaseCollection(name)
		coll.Fields.Add(&core.TextField{Name: "payment_provider"})
		saveMainCollection(t, app, coll)
	}
	if err := ensureManualPaymentProvider(app); err == nil ||
		!strings.Contains(err.Error(), "payment_provider field is not a select field") {
		t.Errorf("text payment_provider must refuse boot, got %v", err)
	}

	app2 := newMainTestApp(t)
	// Absent field defers to ensurePaymentProviderField (boot order),
	// then the widening lands on the field it created.
	for _, name := range []string{"license_keys", "subscriptions"} {
		saveMainCollection(t, app2, core.NewBaseCollection(name))
	}
	if err := ensureManualPaymentProvider(app2); err != nil {
		t.Fatalf("absent payment_provider must defer, got %v", err)
	}
	if err := ensurePaymentProviderField(app2); err != nil {
		t.Fatalf("payment provider ensure: %v", err)
	}
	if err := ensureManualPaymentProvider(app2); err != nil {
		t.Fatalf("manual widening after field creation: %v", err)
	}
	field, _ := mainField(t, app2, "license_keys", "payment_provider").(*core.SelectField)
	if !slices.Contains(field.Values, "manual") {
		t.Errorf("payment_provider values = %v, want manual", field.Values)
	}

	app3 := newMainTestApp(t)
	subs := core.NewBaseCollection("subscriptions")
	subs.Fields.Add(&core.TextField{Name: "status"})
	saveMainCollection(t, app3, subs)
	if err := ensurePauseFields(app3); err == nil ||
		!strings.Contains(err.Error(), "status field is not a select field") {
		t.Errorf("text status must refuse boot, got %v", err)
	}
}

func TestEnsureMigrations_RefuseMissingCollections(t *testing.T) {
	app := newMainTestApp(t)
	cases := []struct {
		name string
		run  func(core.App) error
		want string
	}{
		{"api_key_lookup", ensureAPIKeyLookupField, "tenants collection not found"},
		{"region", ensureRegionField, "tenants collection not found"},
		{"email_verified", ensureEmailVerifiedField, "tenants collection not found"},
		{"password_hash", ensurePasswordHashField, "tenants collection not found"},
		{"password_reset_at", ensurePasswordResetAtField, "tenants collection not found"},
		{"is_trial", ensureIsTrialField, "license_keys collection not found"},
		{"midtrans", ensureMidtransFields, "license_keys collection not found"},
		{"manual", ensureManualPaymentProvider, "license_keys collection not found"},
		{"payment_provider", ensurePaymentProviderField, "license_keys collection not found"},
		{"bundle_id", ensureBundleIDField, "license_keys collection not found"},
		{"addons", ensureAddonsField, "license_keys collection not found"},
		{"pause", ensurePauseFields, "subscriptions collection not found"},
		{"hardware_fingerprint", ensureTenantMachinesHardwareFingerprint, "tenant_machines collection not found"},
		{"trial_registrations", ensureTrialRegistrations, "tenants collection not found"},
		{"trial_claims", ensureTrialClaims, "tenants collection not found"},
		{"tenant_region_events", ensureTenantRegionEvents, "tenants collection not found"},
	}
	for _, tc := range cases {
		if err := tc.run(app); err == nil || !strings.Contains(err.Error(), tc.want) {
			t.Errorf("%s on a volume without its collection = %v, want refusal containing %q",
				tc.name, err, tc.want)
		}
	}

	// Second-collection refusals: license_keys migrates, then the
	// missing subscriptions collection refuses the pair ensures.
	app2 := newMainTestApp(t)
	keys := core.NewBaseCollection("license_keys")
	keys.Fields.Add(&core.SelectField{Name: "payment_provider", MaxSelect: 1,
		Values: []string{"paddle", "midtrans"}})
	saveMainCollection(t, app2, keys)
	for _, tc := range []struct {
		name string
		run  func(core.App) error
	}{
		{"midtrans", ensureMidtransFields},
		{"manual", ensureManualPaymentProvider},
		{"payment_provider", ensurePaymentProviderField},
		{"bundle_id", ensureBundleIDField},
	} {
		if err := tc.run(app2); err == nil ||
			!strings.Contains(err.Error(), "subscriptions collection not found") {
			t.Errorf("%s without subscriptions = %v, want subscriptions refusal", tc.name, err)
		}
	}
}

// TestEnsureMigrations_SaveFailureIsRefusalAndNotPersisted corrupts
// the schema write itself (trigger aborting _collections writes) for
// every field-add and collection-create ensure in main.go: the error
// must name the migration step and nothing may half-persist.
func TestEnsureMigrations_SaveFailureIsRefusalAndNotPersisted(t *testing.T) {
	tenantsOnly := func(t *testing.T, app core.App) {
		saveMainCollection(t, app, core.NewBaseCollection("tenants"))
	}
	keysOnly := func(t *testing.T, app core.App) {
		saveMainCollection(t, app, core.NewBaseCollection("license_keys"))
	}
	pair := func(t *testing.T, app core.App) {
		saveMainCollection(t, app, core.NewBaseCollection("license_keys"))
		saveMainCollection(t, app, core.NewBaseCollection("subscriptions"))
	}
	pairWithProvider := func(t *testing.T, app core.App) {
		for _, name := range []string{"license_keys", "subscriptions"} {
			coll := core.NewBaseCollection(name)
			coll.Fields.Add(&core.SelectField{Name: "payment_provider", MaxSelect: 1,
				Values: []string{"paddle", "midtrans"}})
			saveMainCollection(t, app, coll)
		}
	}
	subsWithStatus := func(values []string, extra ...core.Field) func(t *testing.T, app core.App) {
		return func(t *testing.T, app core.App) {
			coll := core.NewBaseCollection("subscriptions")
			coll.Fields.Add(&core.SelectField{Name: "status", MaxSelect: 1, Values: values})
			coll.Fields.Add(extra...)
			saveMainCollection(t, app, coll)
		}
	}

	cases := []struct {
		name  string
		setup func(t *testing.T, app core.App)
		op    string
		run   func(core.App) error
		want  string
		// absent, when set, is a collection/field that must not exist
		// after the refused migration ("coll" or "coll.field").
		absent string
	}{
		{"api_key_lookup", tenantsOnly, "UPDATE", ensureAPIKeyLookupField, "failed to add api_key_lookup field", "tenants.api_key_lookup"},
		{"region", tenantsOnly, "UPDATE", ensureRegionField, "failed to add region field", "tenants.region"},
		{"email_verified", tenantsOnly, "UPDATE", ensureEmailVerifiedField, "failed to add email_verified field", "tenants.email_verified"},
		{"password_hash", tenantsOnly, "UPDATE", ensurePasswordHashField, "failed to add password_hash field", "tenants.password_hash"},
		{"password_reset_at", tenantsOnly, "UPDATE", ensurePasswordResetAtField, "failed to add password_reset_at field", "tenants.password_reset_at"},
		{"is_trial", keysOnly, "UPDATE", ensureIsTrialField, "failed to add is_trial field", "license_keys.is_trial"},
		{"addons", keysOnly, "UPDATE", ensureAddonsField, "failed to add addons to license_keys", "license_keys.addons"},
		{"midtrans", pair, "UPDATE", ensureMidtransFields, "failed to add midtrans fields to license_keys", "license_keys.midtrans_sub_id"},
		{"payment_provider", pair, "UPDATE", ensurePaymentProviderField, "failed to add payment_provider to license_keys", "license_keys.payment_provider"},
		{"manual", pairWithProvider, "UPDATE", ensureManualPaymentProvider, "failed to add manual to license_keys payment_provider", ""},
		{"bundle_id", pair, "UPDATE", ensureBundleIDField, "failed to add bundle_id to license_keys", "license_keys.bundle_id"},
		{"pause_status", subsWithStatus([]string{"active"}), "UPDATE", ensurePauseFields, "failed to add paused status to subscriptions", ""},
		{"pause_paused_at", subsWithStatus([]string{"active", "paused"}, &core.DateField{Name: "paused_until"}), "UPDATE", ensurePauseFields, "failed to add paused_at to subscriptions", "subscriptions.paused_at"},
		{"pause_paused_until", subsWithStatus([]string{"active", "paused"}, &core.DateField{Name: "paused_at"}), "UPDATE", ensurePauseFields, "failed to add paused_until to subscriptions", "subscriptions.paused_until"},
		{"hardware_fingerprint", func(t *testing.T, app core.App) {
			saveMainCollection(t, app, core.NewBaseCollection("tenant_machines"))
		}, "UPDATE", ensureTenantMachinesHardwareFingerprint, "failed to add hardware_fingerprint to tenant_machines", "tenant_machines.hardware_fingerprint"},
		{"trial_registrations", tenantsOnly, "INSERT", ensureTrialRegistrations, "failed to create trial_registrations collection", "trial_registrations"},
		{"trial_claims", tenantsOnly, "INSERT", ensureTrialClaims, "failed to create trial_claims collection", "trial_claims"},
		{"enterprise_approvals", func(t *testing.T, app core.App) {}, "INSERT", ensureEnterpriseApprovals, "failed to create enterprise_approvals collection", "enterprise_approvals"},
		{"tenant_region_events", tenantsOnly, "INSERT", ensureTenantRegionEvents, "failed to create tenant_region_events collection", "tenant_region_events"},
		{"release_channels", func(t *testing.T, app core.App) {}, "INSERT", ensureReleaseChannels, "failed to create release_channels collection", "release_channels"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			app := newMainTestApp(t)
			tc.setup(t, app)
			corruptCollectionWrites(t, app, tc.op)
			err := tc.run(app)
			if err == nil || !strings.Contains(err.Error(), tc.want) ||
				!strings.Contains(err.Error(), "slice-l corrupt") {
				t.Fatalf("corrupt save = %v, want refusal containing %q and the corruption cause", err, tc.want)
			}
			if tc.absent == "" {
				return
			}
			if collName, fieldName, isField := strings.Cut(tc.absent, "."); isField {
				coll, findErr := app.FindCollectionByNameOrId(collName)
				if findErr != nil {
					t.Fatalf("find %s after refused migration: %v", collName, findErr)
				}
				if coll.Fields.GetByName(fieldName) != nil {
					t.Errorf("%s persisted despite the refused migration", tc.absent)
				}
			} else if _, findErr := app.FindCollectionByNameOrId(tc.absent); findErr == nil {
				t.Errorf("collection %s persisted despite the refused migration", tc.absent)
			}
		})
	}
}

func TestBackfills_ListAndSaveFailuresRefuse(t *testing.T) {
	t.Run("region list failure", checkBackfillRegionListFailure)
	t.Run("region save failure", checkBackfillRegionSaveFailure)
	t.Run("payment_provider list failure", checkBackfillPaymentProviderListFailure)
	t.Run("payment_provider save failure", checkBackfillPaymentProviderSaveFailure)
}

// checkBackfillRegionListFailure is a subtest of TestBackfills_ListAndSaveFailuresRefuse.
func checkBackfillRegionListFailure(t *testing.T) {
	app := newMainTestApp(t)
	tenants := core.NewBaseCollection("tenants")
	tenants.Fields.Add(&core.SelectField{Name: "region", MaxSelect: 1, Values: []string{regionGlobal}})
	saveMainCollection(t, app, tenants)
	if _, err := app.DB().NewQuery("DROP TABLE tenants").Execute(); err != nil {
		t.Fatalf("drop tenants: %v", err)
	}
	if err := backfillTenantRegions(app); err == nil ||
		!strings.Contains(err.Error(), "failed to list tenants for region backfill") {
		t.Errorf("backfill with dropped table = %v, want list refusal", err)
	}
}

// checkBackfillRegionSaveFailure is a subtest of TestBackfills_ListAndSaveFailuresRefuse.
func checkBackfillRegionSaveFailure(t *testing.T) {
	app := newMainTestApp(t)
	tenants := core.NewBaseCollection("tenants")
	tenants.Fields.Add(
		&core.EmailField{Name: "email", Required: true},
		&core.SelectField{Name: "region", MaxSelect: 1, Values: []string{regionGlobal}},
	)
	saveMainCollection(t, app, tenants)
	rec := core.NewRecord(tenants)
	rec.Set("email", "blank-region@example.com")
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed tenant: %v", err)
	}
	if _, err := app.DB().NewQuery(
		"CREATE TRIGGER slice_l_no_tenant_update BEFORE UPDATE ON tenants BEGIN SELECT RAISE(ABORT, 'slice-l corrupt'); END").Execute(); err != nil {
		t.Fatalf("install trigger: %v", err)
	}
	err := ensureRegionField(app)
	if err == nil || !strings.Contains(err.Error(), "failed to backfill region for tenant "+rec.Id) {
		t.Errorf("backfill save failure = %v, want refusal naming the tenant", err)
	}
}

// checkBackfillPaymentProviderListFailure is a subtest of TestBackfills_ListAndSaveFailuresRefuse.
func checkBackfillPaymentProviderListFailure(t *testing.T) {
	app := newMainTestApp(t)
	for _, name := range []string{"license_keys", "subscriptions"} {
		coll := core.NewBaseCollection(name)
		coll.Fields.Add(&core.SelectField{Name: "payment_provider", MaxSelect: 1,
			Values: []string{"paddle", "midtrans", "manual"}})
		saveMainCollection(t, app, coll)
	}
	if _, err := app.DB().NewQuery("DROP TABLE license_keys").Execute(); err != nil {
		t.Fatalf("drop license_keys: %v", err)
	}
	if err := ensurePaymentProviderField(app); err == nil ||
		!strings.Contains(err.Error(), "failed to list license_keys for payment_provider backfill") {
		t.Errorf("payment backfill with dropped table = %v, want list refusal", err)
	}
}

// checkBackfillPaymentProviderSaveFailure is a subtest of TestBackfills_ListAndSaveFailuresRefuse.
func checkBackfillPaymentProviderSaveFailure(t *testing.T) {
	app := newMainTestApp(t)
	var keyRec *core.Record
	for _, name := range []string{"license_keys", "subscriptions"} {
		coll := core.NewBaseCollection(name)
		coll.Fields.Add(&core.SelectField{Name: "payment_provider", MaxSelect: 1,
			Values: []string{"paddle", "midtrans", "manual"}})
		saveMainCollection(t, app, coll)
		if name == "license_keys" {
			keyRec = core.NewRecord(coll)
			if err := app.Save(keyRec); err != nil {
				t.Fatalf("seed license key: %v", err)
			}
		}
	}
	if _, err := app.DB().NewQuery(
		"CREATE TRIGGER slice_l_no_key_update BEFORE UPDATE ON license_keys BEGIN SELECT RAISE(ABORT, 'slice-l corrupt'); END").Execute(); err != nil {
		t.Fatalf("install trigger: %v", err)
	}
	err := ensurePaymentProviderField(app)
	if err == nil || !strings.Contains(err.Error(),
		fmt.Sprintf("failed to backfill payment_provider for license_keys %q", keyRec.Id)) {
		t.Errorf("payment backfill save failure = %v, want refusal naming the record", err)
	}
}

// TestEnsureCreatedCollections_NormalizeLegacyPublicRules pins the
// LSE-5 repair on the existing-collection arm of every programmatic
// creator in main.go: empty-string rules are PUBLIC in PocketBase.
func TestEnsureCreatedCollections_NormalizeLegacyPublicRules(t *testing.T) {
	cases := []struct {
		name string
		run  func(core.App) error
	}{
		{"trial_registrations", ensureTrialRegistrations},
		{"trial_claims", ensureTrialClaims},
		{"enterprise_approvals", ensureEnterpriseApprovals},
		{"tenant_region_events", ensureTenantRegionEvents},
		{"release_channels", ensureReleaseChannels},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			app := newMainTestApp(t)
			coll := core.NewBaseCollection(tc.name)
			public := ""
			coll.ListRule = &public
			coll.ViewRule = &public
			coll.CreateRule = &public
			coll.UpdateRule = &public
			coll.DeleteRule = &public
			saveMainCollection(t, app, coll)
			if err := tc.run(app); err != nil {
				t.Fatalf("ensure %s: %v", tc.name, err)
			}
			after, err := app.FindCollectionByNameOrId(tc.name)
			if err != nil {
				t.Fatalf("find %s: %v", tc.name, err)
			}
			if after.ListRule != nil || after.ViewRule != nil || after.CreateRule != nil ||
				after.UpdateRule != nil || after.DeleteRule != nil {
				t.Errorf("%s rules not normalized to superuser-only: list=%v view=%v create=%v update=%v delete=%v",
					tc.name, after.ListRule, after.ViewRule, after.CreateRule, after.UpdateRule, after.DeleteRule)
			}
		})
	}
}

func TestEnsureGenericAPILocked_CorruptionAndUsersArms(t *testing.T) {
	t.Run("empty users collection is deleted", checkGenericAPILockedDeletesEmptyUsers)
	t.Run("users count failure refuses", checkGenericAPILockedUsersCountFailure)
	t.Run("collection list failure refuses", checkGenericAPILockedCollectionListFailure)
	t.Run("users delete failure refuses", checkGenericAPILockedUsersDeleteFailure)
	t.Run("rule normalization failure refuses and does not persist", checkGenericAPILockedRuleNormalizationFailure)
	t.Run("superuser-only rules are a no-save no-op", checkGenericAPILockedSuperuserOnlyNoOp)
}

// emptyUsersCollection empties and dereferences the default users
// collection so the lock sweep can delete it.
func emptyUsersCollection(t *testing.T, app core.App) {
	t.Helper()
	if _, err := app.DB().NewQuery("DELETE FROM users").Execute(); err != nil {
		t.Fatalf("empty users: %v", err)
	}
	// The test app seeds demo collections with relations into
	// users, which block its deletion; a fresh production volume
	// has no such references. Remove the demo collections (in
	// dependency order, by retry) to reach the production shape.
	// users.rel points back at a demo collection, so drop it first
	// to break the cycle.
	users, err := app.FindCollectionByNameOrId("users")
	if err != nil {
		t.Fatalf("find users: %v", err)
	}
	if users.Fields.GetByName("rel") != nil {
		users.Fields.RemoveByName("rel")
		if err := app.Save(users); err != nil {
			t.Fatalf("drop users.rel: %v", err)
		}
	}
	for {
		colls, err := app.FindAllCollections()
		if err != nil {
			t.Fatalf("list collections: %v", err)
		}
		progress := false
		remaining := 0
		for _, coll := range colls {
			if coll.System || coll.Name == "users" {
				continue
			}
			remaining++
			if err := app.Delete(coll); err == nil {
				progress = true
			}
		}
		if remaining == 0 {
			return
		}
		if !progress {
			t.Fatalf("could not clear demo collections blocking users deletion")
		}
	}
}

// checkGenericAPILockedDeletesEmptyUsers is a subtest of TestEnsureGenericAPILocked_CorruptionAndUsersArms.
func checkGenericAPILockedDeletesEmptyUsers(t *testing.T) {
	app := newMainTestApp(t)
	emptyUsersCollection(t, app)
	logs := captureMainLog(t)
	if err := ensureGenericAPILocked(app); err != nil {
		t.Fatalf("lock sweep: %v", err)
	}
	if _, err := app.FindCollectionByNameOrId("users"); err == nil {
		t.Error("empty default users collection must be deleted by the sweep")
	}
	if !strings.Contains(logs.String(), "deleted default users auth collection") {
		t.Errorf("users deletion not logged:\n%s", logs.String())
	}
}

// checkGenericAPILockedUsersCountFailure is a subtest of TestEnsureGenericAPILocked_CorruptionAndUsersArms.
func checkGenericAPILockedUsersCountFailure(t *testing.T) {
	app := newMainTestApp(t)
	if _, err := app.DB().NewQuery("DROP TABLE users").Execute(); err != nil {
		t.Fatalf("drop users: %v", err)
	}
	if err := ensureGenericAPILocked(app); err == nil ||
		!strings.Contains(err.Error(), "count users records") {
		t.Errorf("sweep with dropped users table = %v, want count refusal", err)
	}
}

// checkGenericAPILockedCollectionListFailure is a subtest of TestEnsureGenericAPILocked_CorruptionAndUsersArms.
func checkGenericAPILockedCollectionListFailure(t *testing.T) {
	app := newMainTestApp(t)
	if _, err := app.DB().NewQuery("DROP TABLE _collections").Execute(); err != nil {
		t.Fatalf("drop _collections: %v", err)
	}
	if err := ensureGenericAPILocked(app); err == nil ||
		!strings.Contains(err.Error(), "list collections") {
		t.Errorf("sweep with dropped _collections = %v, want list refusal", err)
	}
}

// checkGenericAPILockedUsersDeleteFailure is a subtest of TestEnsureGenericAPILocked_CorruptionAndUsersArms.
func checkGenericAPILockedUsersDeleteFailure(t *testing.T) {
	app := newMainTestApp(t)
	emptyUsersCollection(t, app)
	corruptCollectionWrites(t, app, "DELETE")
	if err := ensureGenericAPILocked(app); err == nil ||
		!strings.Contains(err.Error(), "delete default users collection") ||
		!strings.Contains(err.Error(), "slice-l corrupt") {
		t.Errorf("sweep with corrupt collection delete = %v, want delete refusal", err)
	}
}

// checkGenericAPILockedRuleNormalizationFailure is a subtest of TestEnsureGenericAPILocked_CorruptionAndUsersArms.
func checkGenericAPILockedRuleNormalizationFailure(t *testing.T) {
	app := newMainTestApp(t) // users holds records with public rules
	corruptCollectionWrites(t, app, "UPDATE")
	err := ensureGenericAPILocked(app)
	if err == nil || !strings.Contains(err.Error(), "failed to normalize") {
		t.Fatalf("sweep with corrupt collection update = %v, want normalize refusal", err)
	}
	users, findErr := app.FindCollectionByNameOrId("users")
	if findErr != nil {
		t.Fatalf("find users: %v", findErr)
	}
	if users.CreateRule == nil {
		t.Error("users rules changed despite the refused normalization")
	}
}

// checkGenericAPILockedSuperuserOnlyNoOp is a subtest of TestEnsureGenericAPILocked_CorruptionAndUsersArms.
func checkGenericAPILockedSuperuserOnlyNoOp(t *testing.T) {
	app := newMainTestApp(t)
	coll := saveMainCollection(t, app, core.NewBaseCollection("already_locked"))
	corruptCollectionWrites(t, app, "UPDATE")
	if err := ensureSuperuserOnlyRules(app, coll); err != nil {
		t.Errorf("already superuser-only must not attempt a save, got %v", err)
	}
	public := ""
	coll.ListRule = &public
	if err := ensureSuperuserOnlyRules(app, coll); err == nil ||
		!strings.Contains(err.Error(), "failed to normalize already_locked API rules") {
		t.Errorf("public rules with corrupt save = %v, want normalize refusal", err)
	}
}

func TestWarnAdminTenantState_Arms(t *testing.T) {
	app := newMainTestApp(t)
	tenants := core.NewBaseCollection("tenants")
	tenants.Fields.Add(
		&core.EmailField{Name: "email", Required: true},
		&core.BoolField{Name: "email_verified"},
	)
	saveMainCollection(t, app, tenants)
	logs := captureMainLog(t)

	t.Setenv("OZ_ADMIN_EMAIL", "  Boss@Example.COM ")
	warnAdminTenantState(app)
	if !strings.Contains(logs.String(), "no tenants row for the admin identity") ||
		!strings.Contains(logs.String(), "Boss@Example.COM") {
		t.Errorf("missing admin row must warn naming the trimmed identity:\n%s", logs.String())
	}

	rec := core.NewRecord(tenants)
	rec.Set("email", "boss@example.com")
	rec.Set("email_verified", false)
	if err := app.Save(rec); err != nil {
		t.Fatalf("seed admin tenant: %v", err)
	}
	logs.Reset()
	warnAdminTenantState(app)
	if !strings.Contains(logs.String(), "not email_verified") {
		t.Errorf("unverified admin row must warn (possible squat):\n%s", logs.String())
	}

	rec.Set("email_verified", true)
	if err := app.Save(rec); err != nil {
		t.Fatalf("verify admin tenant: %v", err)
	}
	logs.Reset()
	warnAdminTenantState(app)
	if strings.Contains(logs.String(), "WARNING") {
		t.Errorf("verified admin row must not warn:\n%s", logs.String())
	}

	// Blank env falls back to the default admin identity, which has
	// no row on this volume.
	t.Setenv("OZ_ADMIN_EMAIL", "")
	logs.Reset()
	warnAdminTenantState(app)
	if !strings.Contains(logs.String(), "no tenants row for the admin identity") {
		t.Errorf("default admin identity without a row must warn:\n%s", logs.String())
	}
}

func TestRecordRegionChange_Arms(t *testing.T) {
	app := newMainTestApp(t)
	logs := captureMainLog(t)

	recordRegionChange(app, "tenant1", "admin", "global", "global", "no collection yet")
	if !strings.Contains(logs.String(), "event dropped") {
		t.Errorf("missing audit collection must log the dropped event:\n%s", logs.String())
	}

	tenants := saveMainCollection(t, app, core.NewBaseCollection("tenants"))
	tenant := core.NewRecord(tenants)
	if err := app.Save(tenant); err != nil {
		t.Fatalf("seed tenant: %v", err)
	}
	if err := ensureTenantRegionEvents(app); err != nil {
		t.Fatalf("ensure region events: %v", err)
	}
	recordRegionChange(app, tenant.Id, "admin-key", "", regionGlobal, "initial residency")
	rows, err := app.FindAllRecords(tenantRegionEventsCollection)
	if err != nil {
		t.Fatalf("list region events: %v", err)
	}
	if len(rows) != 1 || rows[0].GetString("tenant_id") != tenant.Id ||
		rows[0].GetString("actor") != "admin-key" ||
		rows[0].GetString("to_region") != regionGlobal ||
		rows[0].GetString("reason") != "initial residency" {
		t.Fatalf("audit row = %v, want one row carrying the move", rows)
	}

	logs.Reset()
	recordRegionChange(app, "no-such-tenant", "admin-key", regionGlobal, regionGlobal, "")
	if !strings.Contains(logs.String(), "failed to record") {
		t.Errorf("unrecordable audit event must log, not fail the caller:\n%s", logs.String())
	}
	rows, err = app.FindAllRecords(tenantRegionEventsCollection)
	if err != nil {
		t.Fatalf("list region events after failure: %v", err)
	}
	if len(rows) != 1 {
		t.Errorf("failed audit write left %d rows, want the original 1", len(rows))
	}
}

func TestSignDetachedAndSubscription_InvalidKeyRefuses(t *testing.T) {
	initPrivateKey(t)
	orig := privateKey
	t.Cleanup(func() { privateKey = orig })
	privateKey = &rsa.PrivateKey{} // no modulus: signing must error, not emit garbage
	sig, err := signDetached([]byte("payload"))
	if err == nil || sig != "" {
		t.Errorf("signDetached with invalid key = (%q, %v), want refusal", sig, err)
	}
	payload, signature, err := signSubscription(SubscriptionPayload{TenantID: "t1", MaxLocations: 2})
	if err == nil || payload != "" || signature != "" {
		t.Errorf("signSubscription with invalid key = (%q, %q, %v), want refusal", payload, signature, err)
	}
}

// TestLicenseServeHandler_LateBootRefusalsFailClosed corrupts only the
// late boot steps (conditional triggers, so the main migration list
// succeeds): an identity-collection refusal and a generic-lock sweep
// refusal must both abort boot, naming the step, before schedulers or
// the root redirect mount.
func TestLicenseServeHandler_LateBootRefusalsFailClosed(t *testing.T) {
	boot := func(t *testing.T, app *tests.TestApp) error {
		t.Helper()
		app.OnServe().BindFunc(licenseServeHandler(app))
		router, err := apis.NewRouter(app)
		if err != nil {
			t.Fatalf("create router: %v", err)
		}
		se := &core.ServeEvent{App: app, Router: router, Server: &http.Server{}}
		return app.OnServe().Trigger(se, func(e *core.ServeEvent) error { return nil })
	}

	t.Run("identity migration refusal", func(t *testing.T) {
		initPrivateKey(t)
		resetRateLimiters()
		t.Cleanup(resetRateLimiters)
		launched := stubBootSchedulers(t)
		app := newMainTestApp(t)
		if _, err := app.DB().NewQuery(
			"CREATE TRIGGER slice_l_no_identity BEFORE INSERT ON _collections WHEN NEW.name = 'tenant_identities' BEGIN SELECT RAISE(ABORT, 'slice-l corrupt'); END").Execute(); err != nil {
			t.Fatalf("install trigger: %v", err)
		}
		err := boot(t, app)
		if err == nil || !strings.Contains(err.Error(), "boot migration tenant-identities") {
			t.Fatalf("identity refusal = %v, want boot refusal naming the migration", err)
		}
		select {
		case name := <-launched:
			t.Errorf("scheduler %s launched despite refused boot", name)
		default:
		}
	})

	t.Run("generic lock sweep refusal", func(t *testing.T) {
		initPrivateKey(t)
		resetRateLimiters()
		t.Cleanup(resetRateLimiters)
		stubBootSchedulers(t)
		app := newMainTestApp(t)
		public := core.NewBaseCollection("zz_public")
		empty := ""
		public.ListRule = &empty
		saveMainCollection(t, app, public)
		if _, err := app.DB().NewQuery(
			"CREATE TRIGGER slice_l_no_zz BEFORE UPDATE ON _collections WHEN OLD.name = 'zz_public' BEGIN SELECT RAISE(ABORT, 'slice-l corrupt'); END").Execute(); err != nil {
			t.Fatalf("install trigger: %v", err)
		}
		err := boot(t, app)
		if err == nil || !strings.Contains(err.Error(), "failed to normalize zz_public") {
			t.Fatalf("generic-lock refusal = %v, want boot refusal naming the collection", err)
		}
		after, findErr := app.FindCollectionByNameOrId("zz_public")
		if findErr != nil {
			t.Fatalf("find zz_public: %v", findErr)
		}
		if after.ListRule == nil {
			t.Error("zz_public rules changed despite the refused sweep")
		}
	})
}
