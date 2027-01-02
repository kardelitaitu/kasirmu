package main

import (
	"crypto"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
	"github.com/pocketbase/pocketbase/tests"
)

func TestCRL_EndpointReturnsSignedList(t *testing.T) {
	key, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("failed to generate test rsa key: %v", err)
	}
	prev := privateKey
	privateKey = key
	defer func() { privateKey = prev }()

	app, se := setupDirectApp(t)
	defer app.Cleanup()

	// Seed a revoked license key
	keyCol, err := app.FindCollectionByNameOrId("license_keys")
	if err != nil {
		t.Fatalf("failed to find license_keys collection: %v", err)
	}
	revokedKey := "OZ-PRO-REVOKED-001"
	rec := core.NewRecord(keyCol)
	rec.Set("key", revokedKey)
	rec.Set("tier_key", "pro")
	rec.Set("status", "activated")
	rec.Set("expires_at", futureTestExpiryRFC3339())
	rec.Set("revoked_at", time.Now().UTC().Format(time.RFC3339))
	rec.Set("notes", "fraudulent dispute")
	if err := app.Save(rec); err != nil {
		t.Fatalf("failed to save revoked license key: %v", err)
	}

	// Seed an active (non-revoked) key
	activeKey := "OZ-PRO-ACTIVE-002"
	recActive := core.NewRecord(keyCol)
	recActive.Set("key", activeKey)
	recActive.Set("tier_key", "pro")
	recActive.Set("status", "activated")
	recActive.Set("expires_at", futureTestExpiryRFC3339())
	if err := app.Save(recActive); err != nil {
		t.Fatalf("failed to save active key: %v", err)
	}

	// Seed a revoked tenant
	tenantCol, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("failed to find tenants collection: %v", err)
	}
	tenantRec := core.NewRecord(tenantCol)
	tenantRec.Set("email", "banned@merchant.com")
	tenantRec.Set("status", "revoked")
	tenantRec.Set("api_key", "oz_banned_apikey")
	if err := app.Save(tenantRec); err != nil {
		t.Fatalf("failed to save revoked tenant: %v", err)
	}
	bannedTenantID := tenantRec.Id

	// Mount CRL endpoint
	se.Router.GET("/api/v1/license/crl", handleLicenseCrl(app))
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	req := httptest.NewRequest(http.MethodGet, "/api/v1/license/crl", nil)
	w := httptest.NewRecorder()
	mux.ServeHTTP(w, req)

	if w.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body: %s", w.Code, w.Body.String())
	}

	var resp CrlResponse
	if err := json.Unmarshal(w.Body.Bytes(), &resp); err != nil {
		t.Fatalf("failed to unmarshal response: %v", err)
	}

	if resp.Payload == "" || resp.Signature == "" {
		t.Fatalf("empty payload or signature: %+v", resp)
	}

	// Verify RSA signature
	sigBytes, err := base64.StdEncoding.DecodeString(resp.Signature)
	if err != nil {
		t.Fatalf("failed to decode signature base64: %v", err)
	}
	hash := sha256.Sum256([]byte(resp.Payload))
	pubKey := &key.PublicKey
	if err := rsa.VerifyPKCS1v15(pubKey, crypto.SHA256, hash[:], sigBytes); err != nil {
		t.Fatalf("signature verification failed: %v", err)
	}

	// Parse payload
	var payload CrlPayload
	if err := json.Unmarshal([]byte(resp.Payload), &payload); err != nil {
		t.Fatalf("failed to parse payload json: %v", err)
	}

	if payload.Issuer != "kasir.mu" {
		t.Errorf("issuer = %q, want 'kasir.mu'", payload.Issuer)
	}

	// Hash only: the public CRL must never broadcast a bearer-shaped
	// cleartext key. Clients match by SHA-256 digest.
	if strings.Contains(resp.Payload, revokedKey) || strings.Contains(resp.Payload, activeKey) {
		t.Errorf("CRL payload leaks a cleartext license key: %s", resp.Payload)
	}
	if strings.Contains(resp.Payload, "fraudulent dispute") {
		t.Errorf("CRL payload leaks internal license-key notes: %s", resp.Payload)
	}
	if strings.Contains(resp.Payload, `"key":`) {
		t.Errorf("CRL payload still emits the cleartext key field: %s", resp.Payload)
	}
	foundKey := false
	expectedHash := sha256.Sum256([]byte(revokedKey))
	expectedHashHex := hex.EncodeToString(expectedHash[:])
	activeHash := sha256.Sum256([]byte(activeKey))
	activeHashHex := hex.EncodeToString(activeHash[:])

	for _, entry := range payload.Entries {
		if entry.KeyHash == expectedHashHex {
			foundKey = true
			// The notes column is internal operator text (it can name
			// people, disputes, emails); the CRL is public and
			// unauthenticated, so it must never be republished as the
			// entry reason. The client treats reason as optional.
			if entry.Reason != "" {
				t.Errorf("entry.Reason = %q, want empty (internal notes must not be published)", entry.Reason)
			}
		}
		if entry.KeyHash == activeHashHex {
			t.Errorf("active key hash should not be in CRL entries!")
		}
	}
	if !foundKey {
		t.Errorf("revoked key hash %q was not found in CRL entries", expectedHashHex)
	}

	// Verify revoked tenant is present
	foundTenant := false
	for _, tID := range payload.RevokedTenants {
		if tID == bannedTenantID {
			foundTenant = true
		}
	}
	if !foundTenant {
		t.Errorf("revoked tenant %q was not found in RevokedTenants list", bannedTenantID)
	}
}

func TestCRL_EmptyAndDeviceRevocations(t *testing.T) {
	key, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatalf("failed to generate test rsa key: %v", err)
	}
	prev := privateKey
	privateKey = key
	defer func() { privateKey = prev }()

	app, se := setupDirectApp(t)
	defer app.Cleanup()

	// Seed a tenant first so foreign relation is valid
	tenantCol, err := app.FindCollectionByNameOrId("tenants")
	if err != nil {
		t.Fatalf("failed to find tenants collection: %v", err)
	}
	tenantRec := core.NewRecord(tenantCol)
	tenantRec.Set("email", "owner@merchant.com")
	tenantRec.Set("status", "active")
	tenantRec.Set("api_key", "oz_active_key_999")
	if err := app.Save(tenantRec); err != nil {
		t.Fatalf("failed to save tenant: %v", err)
	}

	// Seed a revoked device
	machCol, err := app.FindCollectionByNameOrId("tenant_machines")
	if err != nil {
		t.Fatalf("failed to find tenant_machines collection: %v", err)
	}
	machRec := core.NewRecord(machCol)
	machRec.Set("machine_id", "stolen-tablet-999")
	machRec.Set("tenant_id", tenantRec.Id)
	machRec.Set("revoked_at", time.Now().UTC().Format(time.RFC3339))
	if err := app.Save(machRec); err != nil {
		t.Fatalf("failed to save revoked device: %v", err)
	}

	se.Router.GET("/api/v1/license/crl", handleLicenseCrl(app))
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux failed: %v", err)
	}

	req := httptest.NewRequest(http.MethodGet, "/api/v1/license/crl", nil)
	w := httptest.NewRecorder()
	mux.ServeHTTP(w, req)

	if w.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200", w.Code)
	}

	var resp CrlResponse
	if err := json.Unmarshal(w.Body.Bytes(), &resp); err != nil {
		t.Fatalf("unmarshal error: %v", err)
	}

	var payload CrlPayload
	if err := json.Unmarshal([]byte(resp.Payload), &payload); err != nil {
		t.Fatalf("payload parse error: %v", err)
	}

	if len(payload.Entries) != 0 {
		t.Errorf("expected 0 entries, got %d", len(payload.Entries))
	}
	if len(payload.RevokedTenants) != 0 {
		t.Errorf("expected 0 revoked tenants, got %d", len(payload.RevokedTenants))
	}

	foundDevice := false
	for _, dev := range payload.RevokedDevices {
		if dev == "stolen-tablet-999" {
			foundDevice = true
		}
	}
	if !foundDevice {
		t.Errorf("stolen-tablet-999 was not found in revoked_devices: %+v", payload.RevokedDevices)
	}
}

// TestCRL_BuildFailsClosedOnQueryError: a CRL built from a failed query
// must error, never sign a possibly-empty list that silently un-revokes
// every key/tenant/device until the next successful fetch. A bare test
// app has no business collections, so every query fails.
func TestCRL_BuildFailsClosedOnQueryError(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	payload, err := buildCrlPayload(app)
	if err == nil {
		t.Fatalf("expected error when CRL queries fail, got payload %+v", payload)
	}
	if payload != nil {
		t.Errorf("payload must be nil on query failure, got %+v", payload)
	}
}

// TestCRL_PaginatesBeyondPageCap: the CRL queries must not silently
// truncate at one page. A signed list missing every revocation past the
// page cap un-revokes those keys/tenants/devices for every client that
// trusts it — worse than failing, because the signature vouches for the
// incomplete list. Seed one row past the historical 5000 cap in each of
// the three collections (bulk SQL, so the test stays fast) and require
// every row in the payload.
func TestCRL_PaginatesBeyondPageCap(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	const rows = 5001
	stmts := []string{
		`WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 5001)
		 INSERT INTO license_keys (id, key, tier_key, status, revoked_at, created, updated)
		 SELECT printf('k%014d', n), 'CRL-KEY-' || n, 'pro', 'activated',
		        '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z' FROM seq`,
		`WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 5001)
		 INSERT INTO tenants (id, email, api_key, status, created, updated)
		 SELECT printf('t%014d', n), 'revoked' || n || '@example.com', 'crl-key-' || n, 'revoked',
		        '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z' FROM seq`,
		`WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 5001)
		 INSERT INTO tenant_machines (id, tenant_id, machine_id, revoked_at, created, updated)
		 SELECT printf('m%014d', n), '', 'crl-machine-' || n,
		        '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z' FROM seq`,
	}
	for _, stmt := range stmts {
		if _, err := app.DB().NewQuery(stmt).Execute(); err != nil {
			t.Fatalf("bulk seed: %v", err)
		}
	}

	payload, err := buildCrlPayload(app)
	if err != nil {
		t.Fatalf("buildCrlPayload: %v", err)
	}
	if len(payload.Entries) < rows {
		t.Errorf("entries = %d, want at least %d (page cap silently un-revokes the rest)", len(payload.Entries), rows)
	}
	if len(payload.RevokedTenants) < rows {
		t.Errorf("revoked_tenants = %d, want at least %d", len(payload.RevokedTenants), rows)
	}
	if len(payload.RevokedDevices) < rows {
		t.Errorf("revoked_devices = %d, want at least %d", len(payload.RevokedDevices), rows)
	}
}

// ── Wave-3 remainder: query-failure, skip and sign/marshal arms ──────

// TestCRL_BuildFailsClosedOnTenantAndMachineQueryError: the license_keys
// arm is pinned by TestCRL_BuildFailsClosedOnQueryError; the tenants and
// tenant_machines queries must fail closed the same way — signing a list
// built without them would silently un-revoke every tenant/device.
func TestCRL_BuildFailsClosedOnTenantAndMachineQueryError(t *testing.T) {
	for _, tc := range []struct {
		table string
		want  string
	}{
		{"tenants", "crl: query tenants"},
		{"tenant_machines", "crl: query tenant_machines"},
	} {
		app, _ := setupDirectApp(t)
		if _, err := app.DB().NewQuery("DROP TABLE " + tc.table).Execute(); err != nil {
			t.Fatalf("drop %s: %v", tc.table, err)
		}
		payload, err := buildCrlPayload(app)
		if err == nil || !strings.Contains(err.Error(), tc.want) {
			t.Errorf("drop %s: err = %v, want %q", tc.table, err, tc.want)
		}
		if payload != nil {
			t.Errorf("drop %s: payload must be nil on query failure, got %+v", tc.table, payload)
		}
		app.Cleanup()
	}
}

// TestCRL_SkipsEmptyKeyAndMachineAndStampsMissingRevokedAt: rows that
// carry no key/machine_id contribute nothing (an empty-string hash or
// device would revoke by a value every client can guess), and a revoked
// key whose revoked_at does not parse is stamped with the issue time
// instead of emitting an empty/invalid timestamp clients would reject —
// dropping the entry would un-revoke the key.
func TestCRL_SkipsEmptyKeyAndMachineAndStampsMissingRevokedAt(t *testing.T) {
	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	stmts := []string{
		`INSERT INTO license_keys (id, key, tier_key, status, revoked_at, created, updated)
		 VALUES ('crl-empty-key-01', '', 'pro', 'activated',
		         '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z')`,
		`INSERT INTO license_keys (id, key, tier_key, status, revoked_at, created, updated)
		 VALUES ('crl-bad-date-001', 'CRL-KEY-BAD-DATE', 'pro', 'activated',
		         'not-a-date', '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z')`,
		`INSERT INTO tenant_machines (id, tenant_id, machine_id, revoked_at, created, updated)
		 VALUES ('crl-empty-mach01', '', '', '2026-01-01 00:00:00.000Z',
		         '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z')`,
		`INSERT INTO tenant_machines (id, tenant_id, machine_id, revoked_at, created, updated)
		 VALUES ('crl-real-mach001', '', 'stolen-tablet-001', '2026-01-01 00:00:00.000Z',
		         '2026-01-01 00:00:00.000Z', '2026-01-01 00:00:00.000Z')`,
	}
	for _, stmt := range stmts {
		if _, err := app.DB().NewQuery(stmt).Execute(); err != nil {
			t.Fatalf("seed: %v", err)
		}
	}

	before := time.Now().UTC().Add(-time.Minute)
	payload, err := buildCrlPayload(app)
	if err != nil {
		t.Fatalf("buildCrlPayload: %v", err)
	}
	if len(payload.Entries) != 1 {
		t.Fatalf("entries = %+v, want exactly the bad-date key (empty key skipped)", payload.Entries)
	}
	wantHash := sha256.Sum256([]byte("CRL-KEY-BAD-DATE"))
	if payload.Entries[0].KeyHash != hex.EncodeToString(wantHash[:]) {
		t.Errorf("entry hash = %q, want the bad-date key's hash", payload.Entries[0].KeyHash)
	}
	stamped, err := time.Parse(time.RFC3339, payload.Entries[0].RevokedAt)
	if err != nil || stamped.Before(before) || stamped.After(time.Now().UTC().Add(time.Minute)) {
		t.Errorf("revoked_at = %q (parse err %v), want a fresh RFC3339 stamp", payload.Entries[0].RevokedAt, err)
	}
	if len(payload.RevokedDevices) != 1 || payload.RevokedDevices[0] != "stolen-tablet-001" {
		t.Errorf("revoked_devices = %v, want only the named device (empty machine_id skipped)", payload.RevokedDevices)
	}
}

var errCrlDown = errors.New("crl dependency down (simulated)")

// stubCrlSeams replaces the marshal/sign seams for one test and returns
// a restore func (also registered with t.Cleanup).
func stubCrlSeams(t *testing.T, marshal func(any) ([]byte, error), sign func([]byte) (string, error)) func() {
	t.Helper()
	origMarshal, origSign := crlMarshalPayload, crlSignPayload
	if marshal != nil {
		crlMarshalPayload = marshal
	}
	if sign != nil {
		crlSignPayload = sign
	}
	restore := func() { crlMarshalPayload, crlSignPayload = origMarshal, origSign }
	t.Cleanup(restore)
	return restore
}

// TestBuildSignedCrl_FailureArmsFailClosed: a payload that cannot be
// built, serialized or signed must error — never return an unsigned or
// empty list a client might trust as "nothing revoked".
func TestBuildSignedCrl_FailureArmsFailClosed(t *testing.T) {
	// Build arm: a bare app has no business collections.
	bare, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("bare test app: %v", err)
	}
	defer bare.Cleanup()
	if resp, err := buildSignedCrl(bare); err == nil || resp != nil ||
		!strings.Contains(err.Error(), "crl: query license_keys") {
		t.Errorf("build failure: resp = %+v, err = %v, want nil + query error", resp, err)
	}

	app, _ := setupDirectApp(t)
	defer app.Cleanup()

	restore := stubCrlSeams(t, func(any) ([]byte, error) { return nil, errCrlDown }, nil)
	if resp, err := buildSignedCrl(app); resp != nil || !errors.Is(err, errCrlDown) ||
		!strings.Contains(err.Error(), "crl: serialize payload") {
		t.Errorf("marshal failure: resp = %+v, err = %v, want nil + wrapped serialize error", resp, err)
	}
	restore()

	stubCrlSeams(t, nil, func([]byte) (string, error) { return "", errCrlDown })
	if resp, err := buildSignedCrl(app); resp != nil || !errors.Is(err, errCrlDown) ||
		!strings.Contains(err.Error(), "crl: sign payload") {
		t.Errorf("sign failure: resp = %+v, err = %v, want nil + wrapped sign error", resp, err)
	}
}

// TestCRL_Handler500OnSignFailureThenRecovers: the public endpoint
// answers a generic 500 (no internal detail) when signing fails, the
// failure is not cached, and the next request after recovery serves the
// signed list with the public cache header.
func TestCRL_Handler500OnSignFailureThenRecovers(t *testing.T) {
	app, se := setupDirectApp(t)
	defer app.Cleanup()
	se.Router.GET("/api/v1/license/crl", handleLicenseCrl(app))
	mux, err := se.Router.BuildMux()
	if err != nil {
		t.Fatalf("BuildMux: %v", err)
	}
	get := func() *httptest.ResponseRecorder {
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/api/v1/license/crl", nil))
		return rec
	}

	restore := stubCrlSeams(t, nil, func([]byte) (string, error) { return "", errCrlDown })
	rec := get()
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("sign failure: status = %d, want 500; body: %s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "failed to build revocation list") ||
		strings.Contains(rec.Body.String(), errCrlDown.Error()) {
		t.Errorf("500 body must be generic, got: %s", rec.Body.String())
	}
	restore()

	rec = get()
	if rec.Code != http.StatusOK {
		t.Fatalf("after recovery: status = %d, want 200 (failure must not be cached); body: %s",
			rec.Code, rec.Body.String())
	}
	if got := rec.Header().Get("Cache-Control"); got != "public, max-age=60" {
		t.Errorf("Cache-Control = %q, want public, max-age=60", got)
	}
	// A second request inside the TTL serves the cached signed list
	// byte-identically instead of re-signing.
	cached := get()
	if cached.Code != http.StatusOK || cached.Body.String() != rec.Body.String() {
		t.Errorf("cached CRL: status = %d, body differs from first response", cached.Code)
	}
}
