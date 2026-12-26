package main

import (
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// Wave5 network doors: PocketBase ships ReadHeaderTimeout=1m,
// Read/WriteTimeout=5m and no IdleTimeout/MaxHeaderBytes override
// (apis/serve.go). The licence API is small JSON behind a proxy, so the
// header/idle windows can be far tighter than the file-transfer defaults.
func TestHardenLicenseHTTPServer_TightensHeaderAndIdleWindows(t *testing.T) {
	srv := &http.Server{
		ReadTimeout:       5 * time.Minute,
		WriteTimeout:      5 * time.Minute,
		ReadHeaderTimeout: time.Minute,
	}
	hardenLicenseHTTPServer(srv)
	if srv.ReadHeaderTimeout != licenseReadHeaderTimeout {
		t.Errorf("ReadHeaderTimeout = %v, want %v", srv.ReadHeaderTimeout, licenseReadHeaderTimeout)
	}
	if srv.IdleTimeout != licenseIdleTimeout {
		t.Errorf("IdleTimeout = %v, want %v", srv.IdleTimeout, licenseIdleTimeout)
	}
	if srv.MaxHeaderBytes != licenseMaxHeaderBytes {
		t.Errorf("MaxHeaderBytes = %d, want %d", srv.MaxHeaderBytes, licenseMaxHeaderBytes)
	}
	// Body/response windows stay at PocketBase's values: the superuser
	// backup/file surface shares this server via the operator tunnel.
	if srv.ReadTimeout != 5*time.Minute || srv.WriteTimeout != 5*time.Minute {
		t.Errorf("Read/WriteTimeout changed to %v/%v, want PocketBase 5m/5m", srv.ReadTimeout, srv.WriteTimeout)
	}
	hardenLicenseHTTPServer(nil) // must not panic
}

// Every /api/v1 handler that decodes a body caps it except the
// admin-gated ones; the router-level cap is the backstop so a future
// (or admin) handler cannot buffer an unbounded body.
func TestApplyLicenseBodyCap_CapsAPIV1BodiesOnly(t *testing.T) {
	oversized := strings.Repeat("x", licenseMaxBodyBytes+1024)

	e := &core.RequestEvent{}
	e.Request = httptest.NewRequest(http.MethodPost, "/api/v1/admin/license-addons", strings.NewReader(oversized))
	e.Response = httptest.NewRecorder()
	applyLicenseBodyCap(e)
	if _, err := io.ReadAll(e.Request.Body); err == nil {
		t.Fatal("oversized /api/v1 body read without error; cap not applied")
	}

	// PocketBase's own surface (superuser backup upload via tunnel) is
	// not capped by this middleware.
	e2 := &core.RequestEvent{}
	e2.Request = httptest.NewRequest(http.MethodPost, "/api/backups/upload", strings.NewReader(oversized))
	e2.Response = httptest.NewRecorder()
	applyLicenseBodyCap(e2)
	got, err := io.ReadAll(e2.Request.Body)
	if err != nil || len(got) != len(oversized) {
		t.Fatalf("non-/api/v1 body altered: len=%d err=%v", len(got), err)
	}

	// A bodyless request must be a no-op, not a panic.
	e3 := &core.RequestEvent{}
	e3.Request = httptest.NewRequest(http.MethodGet, "/api/v1/license/crl", nil)
	e3.Response = httptest.NewRecorder()
	applyLicenseBodyCap(e3)
}

// The CRL endpoint is unauthenticated and used to run three DB queries
// plus an RSA signature per request. Within the TTL the signed response
// is served from cache; after it, the list is rebuilt; errors are
// never cached (a transient DB failure must not pin a 500).
func TestCrlCache_ServesWithinTTLAndRebuildsAfter(t *testing.T) {
	now := time.Unix(1_700_000_000, 0)
	cache := &crlCache{ttl: time.Minute, now: func() time.Time { return now }}
	builds := 0
	build := func() (*CrlResponse, error) {
		builds++
		return &CrlResponse{Payload: "p", Signature: "s"}, nil
	}
	owner := &struct{ id int }{1}

	for i := 0; i < 3; i++ {
		resp, err := cache.get(owner, build)
		if err != nil || resp.Payload != "p" {
			t.Fatalf("get %d: resp=%v err=%v", i, resp, err)
		}
	}
	if builds != 1 {
		t.Fatalf("builds within TTL = %d, want 1", builds)
	}

	now = now.Add(2 * time.Minute)
	if _, err := cache.get(owner, build); err != nil {
		t.Fatalf("get after TTL: %v", err)
	}
	if builds != 2 {
		t.Fatalf("builds after TTL = %d, want 2", builds)
	}

	// A different app instance (tests, a rebuilt server) never inherits
	// another instance's signed list.
	other := &struct{ id int }{2}
	if _, err := cache.get(other, build); err != nil {
		t.Fatalf("get other owner: %v", err)
	}
	if builds != 3 {
		t.Fatalf("builds for other owner = %d, want 3", builds)
	}
}

func TestCrlCache_DoesNotCacheErrors(t *testing.T) {
	cache := &crlCache{ttl: time.Minute, now: time.Now}
	owner := &struct{ id int }{1}
	fail := func() (*CrlResponse, error) { return nil, errors.New("db down") }
	if _, err := cache.get(owner, fail); err == nil {
		t.Fatal("expected build error")
	}
	ok := func() (*CrlResponse, error) { return &CrlResponse{Payload: "p"}, nil }
	resp, err := cache.get(owner, ok)
	if err != nil || resp.Payload != "p" {
		t.Fatalf("error was cached: resp=%v err=%v", resp, err)
	}
}

// pairingStartLimiter/pairingClaimLimiter were missing from the sweep
// loop, so their per-IP entry maps grew for the life of the process.
func TestSweepAllWindowLimiters_IncludesPairingLimiters(t *testing.T) {
	stale := time.Now().Add(-2 * time.Hour)
	for _, wl := range []*windowLimiter{pairingStartLimiter, pairingClaimLimiter} {
		wl.mu.Lock()
		wl.entries["198.51.100.7"] = &windowEntry{count: 1, start: stale}
		wl.mu.Unlock()
	}
	sweepAllWindowLimiters()
	for name, wl := range map[string]*windowLimiter{
		"pairingStart": pairingStartLimiter,
		"pairingClaim": pairingClaimLimiter,
	} {
		wl.mu.Lock()
		_, ok := wl.entries["198.51.100.7"]
		wl.mu.Unlock()
		if ok {
			t.Errorf("%s limiter entry survived sweep; map grows unbounded", name)
		}
	}
}
