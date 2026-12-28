// Certificate/Licence Revocation List (CRL) for ADR #58 §2.1 / §2.2.
//
// GET /api/v1/license/crl provides a public, cryptographically signed list
// of revoked license keys, tenants, and devices. This enables offline clients
// and syncing devices to instantaneously detect and enforce revocation of
// compromised, fraudulent, or chargebacked credentials.
//
// The payload is signed with the licence server's RSA-2048 private key using
// PKCS1v15/SHA-256 (via signDetached) and is verified on the client using
// LICENSE_PUBLIC_KEY_PEM.
package main

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"log"
	"net/http"
	"sync"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// CrlEntry represents one revoked license key in the CRL. Hash only:
// the CRL is public and unauthenticated, so it must never broadcast a
// bearer-shaped cleartext key; clients match by SHA-256 digest.
type CrlEntry struct {
	// SHA-256 hex digest of the revoked key
	KeyHash string `json:"key_hash"`
	// Tenant ID the key was activated by, if known
	TenantID string `json:"tenant_id,omitempty"`
	// RFC 3339 timestamp when the key was revoked
	RevokedAt string `json:"revoked_at"`
	// Reason is retained for wire compatibility with older clients
	// (which parse it as optional) but is NEVER populated: the only
	// source was the license_keys.notes column, internal operator
	// text that can name people and disputes, and this payload is
	// public and unauthenticated.
	Reason string `json:"reason,omitempty"`
}

// CrlPayload is the canonical data structure signed by the license server.
type CrlPayload struct {
	// Issuer identifier (kasir.mu)
	Issuer string `json:"issuer"`
	// RFC 3339 timestamp when the CRL was issued
	IssuedAt string `json:"issued_at"`
	// List of revoked license key entries
	Entries []CrlEntry `json:"entries"`
	// List of tenant IDs whose status is "revoked"
	RevokedTenants []string `json:"revoked_tenants"`
	// List of machine IDs explicitly revoked
	RevokedDevices []string `json:"revoked_devices"`
}

// CrlResponse is the HTTP response envelope returned to callers.
type CrlResponse struct {
	// Canonical JSON string of the CrlPayload
	Payload string `json:"payload"`
	// Base64 RSA-2048 PKCS1v15 SHA-256 signature over Payload
	Signature string `json:"signature"`
}

// crlPageSize is the per-query page size for CRL collection scans.
// It is a page size, not a cap: findAllCrlRecords pages until a short
// page, because a signed CRL silently truncated at one page would
// un-revoke every entity past the cap for every trusting client.
const crlPageSize = 5000

// findAllCrlRecords returns every record matching filter, paging by
// crlPageSize. The id tiebreaker in sort keeps page boundaries stable
// when many rows share a revoked_at/updated timestamp.
func findAllCrlRecords(app core.App, collection, filter, sort string) ([]*core.Record, error) {
	var all []*core.Record
	for offset := 0; ; offset += crlPageSize {
		page, err := app.FindRecordsByFilter(collection, filter, sort, crlPageSize, offset, nil)
		if err != nil {
			return nil, err
		}
		all = append(all, page...)
		if len(page) < crlPageSize {
			return all, nil
		}
	}
}

// buildCrlPayload queries the database for all revoked entities and constructs a CrlPayload.
func buildCrlPayload(app core.App) (*CrlPayload, error) {
	// 1. Revoked license keys
	keyRecords, err := findAllCrlRecords(app, "license_keys", "revoked_at != ''", "-revoked_at,id")
	if err != nil {
		// Fail closed: signing a list built from a failed query would
		// silently un-revoke everyone until the next fetch.
		return nil, fmt.Errorf("crl: query license_keys: %w", err)
	}

	entries := make([]CrlEntry, 0, len(keyRecords))
	for _, rec := range keyRecords {
		keyStr := rec.GetString("key")
		if keyStr == "" {
			continue
		}
		h := sha256.Sum256([]byte(keyStr))
		revokedAt := formatDateField(rec, "revoked_at")
		if revokedAt == "" {
			revokedAt = time.Now().UTC().Format(time.RFC3339)
		}
		entries = append(entries, CrlEntry{
			KeyHash:   hex.EncodeToString(h[:]),
			TenantID:  rec.GetString("activated_by"),
			RevokedAt: revokedAt,
		})
	}

	// 2. Revoked tenants
	tenantRecords, err := findAllCrlRecords(app, "tenants", "status = 'revoked'", "-updated,id")
	if err != nil {
		// Fail closed: signing a list built from a failed query would
		// silently un-revoke everyone until the next fetch.
		return nil, fmt.Errorf("crl: query tenants: %w", err)
	}

	revokedTenants := make([]string, 0, len(tenantRecords))
	for _, rec := range tenantRecords {
		revokedTenants = append(revokedTenants, rec.Id)
	}

	// 3. Revoked devices
	machineRecords, err := findAllCrlRecords(app, "tenant_machines", "revoked_at != ''", "-revoked_at,id")
	if err != nil {
		// Fail closed: signing a list built from a failed query would
		// silently un-revoke everyone until the next fetch.
		return nil, fmt.Errorf("crl: query tenant_machines: %w", err)
	}

	revokedDevices := make([]string, 0, len(machineRecords))
	for _, rec := range machineRecords {
		mID := rec.GetString("machine_id")
		if mID != "" {
			revokedDevices = append(revokedDevices, mID)
		}
	}

	return &CrlPayload{
		Issuer:         "kasir.mu",
		IssuedAt:       time.Now().UTC().Format(time.RFC3339),
		Entries:        entries,
		RevokedTenants: revokedTenants,
		RevokedDevices: revokedDevices,
	}, nil
}

// crlCacheTTL bounds how stale a served CRL may be. Revocation is not
// a per-second signal (clients also cache the list offline), and a
// minute of staleness buys the endpoint immunity from being used as an
// unauthenticated CPU amplifier: without the cache every request ran
// three paged DB scans plus an RSA-2048 signature.
const crlCacheTTL = time.Minute

// crlCache holds the last signed CRL response for one app instance.
// The owner check keeps a rebuilt app (or a test's fresh TestApp) from
// inheriting another instance's list; errors are never cached, so a
// transient DB failure cannot pin a 500 for the TTL.
type crlCache struct {
	mu      sync.Mutex
	owner   any
	resp    *CrlResponse
	expires time.Time
	ttl     time.Duration
	now     func() time.Time
}

func (c *crlCache) get(owner any, build func() (*CrlResponse, error)) (*CrlResponse, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.resp != nil && c.owner == owner && c.now().Before(c.expires) {
		return c.resp, nil
	}
	resp, err := build()
	if err != nil {
		return nil, err
	}
	c.owner = owner
	c.resp = resp
	c.expires = c.now().Add(c.ttl)
	return resp, nil
}

var licenseCrlCache = &crlCache{ttl: crlCacheTTL, now: time.Now}

// crlMarshalPayload and crlSignPayload are the fault-injection seams
// for buildSignedCrl's serialize/sign arms: a CrlPayload of plain
// strings cannot fail to marshal and a loaded RSA key cannot fail to
// sign, so without seams those fail-closed arms are unprovable.
// Production never reassigns them; tests stub them to prove a
// serialize/sign failure errors instead of serving an unsigned or
// empty revocation list.
var (
	crlMarshalPayload = jsonMarshal
	crlSignPayload    = signDetached
)

// buildSignedCrl builds and signs a fresh CRL response.
func buildSignedCrl(app core.App) (*CrlResponse, error) {
	payload, err := buildCrlPayload(app)
	if err != nil {
		return nil, err
	}
	payloadBytes, err := crlMarshalPayload(payload)
	if err != nil {
		return nil, fmt.Errorf("crl: serialize payload: %w", err)
	}
	sig, err := crlSignPayload(payloadBytes)
	if err != nil {
		return nil, fmt.Errorf("crl: sign payload: %w", err)
	}
	return &CrlResponse{Payload: string(payloadBytes), Signature: sig}, nil
}

// handleLicenseCrl returns the signed Certificate/Licence Revocation List.
//
// Unauthenticated by design: any POS terminal or sync node, even before
// activation or after credentials lapse, can inspect the revocation list.
// The signed response is cached for crlCacheTTL (see crlCache) and
// marked publicly cacheable for the same window, so neither this
// process nor the edge re-signs per request.
func handleLicenseCrl(app core.App) func(e *core.RequestEvent) error {
	return func(e *core.RequestEvent) error {
		resp, err := licenseCrlCache.get(app, func() (*CrlResponse, error) {
			return buildSignedCrl(app)
		})
		if err != nil {
			log.Printf("crl: %v", err)
			return e.JSON(http.StatusInternalServerError, map[string]any{
				"error": "failed to build revocation list",
			})
		}
		e.Response.Header().Set("Cache-Control", "public, max-age=60")
		return e.JSON(http.StatusOK, resp)
	}
}
