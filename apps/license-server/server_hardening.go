package main

import (
	"net/http"
	"strings"
	"time"

	"github.com/pocketbase/pocketbase/core"
)

// Network-door hardening for the licence HTTP server (Wave5).
//
// PocketBase's apis.Serve builds the http.Server with file-transfer
// defaults — ReadHeaderTimeout 1m, Read/WriteTimeout 5m, IdleTimeout
// unset (so keep-alive idles inherit the 5m ReadTimeout) and
// MaxHeaderBytes unset (Go's 1 MiB default) — and exposes it as
// ServeEvent.Server precisely so apps can adjust it. The custom
// licence API is small JSON behind Caddy/Cloudflare, which deliver
// complete headers promptly, so the header and idle windows can be
// far tighter: a slowloris peer gets 10s to finish its headers
// instead of a minute, and an idle keep-alive connection is reaped
// after a minute instead of five.
//
// Read/WriteTimeout deliberately stay at PocketBase's 5m: the
// superuser backup/file surface shares this server through the
// operator tunnel, and a slow backup upload is legitimate there.
const (
	licenseReadHeaderTimeout = 10 * time.Second
	licenseIdleTimeout       = time.Minute
	// 64 KiB is far above any header set this API accepts (bearer
	// tokens, session cookies, X-Forwarded-For chains) and far below
	// Go's 1 MiB default buffer per connection.
	licenseMaxHeaderBytes = 64 << 10
	// licenseMaxBodyBytes is the router-level cap for /api/v1 bodies.
	// It equals the largest per-handler cap (the payment webhooks at
	// 256 KiB); every other handler caps at 64 KiB or less. The
	// router cap exists for the handlers that decode without their
	// own MaxBytesReader (the admin-gated ones) and for any future
	// handler that forgets: no /api/v1 request can make the server
	// buffer an unbounded body.
	licenseMaxBodyBytes = 256 << 10
	// adminMaxBodyBytes caps admin-handler JSON bodies at the same
	// 64 KiB the public licence handlers use. Admin auth runs first,
	// so this bounds an authenticated-but-hostile (or compromised)
	// admin client, and it holds even where a handler is mounted
	// without the router-level cap.
	adminMaxBodyBytes = 64 << 10
)

// hardenLicenseHTTPServer applies the timeouts above to PocketBase's
// server. Called from the OnServe hook, before the listener starts.
func hardenLicenseHTTPServer(srv *http.Server) {
	if srv == nil {
		return
	}
	srv.ReadHeaderTimeout = licenseReadHeaderTimeout
	srv.IdleTimeout = licenseIdleTimeout
	srv.MaxHeaderBytes = licenseMaxHeaderBytes
}

// applyLicenseBodyCap wraps the request body in a MaxBytesReader for
// the custom /api/v1 surface. PocketBase's own routes (/api/collections,
// /api/backups, the admin SPA) are untouched: superuser file transfer
// through the operator tunnel is legitimately larger, and that surface
// is denied at the Caddy edge in the unified deployment.
func applyLicenseBodyCap(e *core.RequestEvent) {
	if e.Request == nil || e.Request.Body == nil {
		return
	}
	if !strings.HasPrefix(e.Request.URL.Path, "/api/v1/") {
		return
	}
	e.Request.Body = http.MaxBytesReader(e.Response, e.Request.Body, licenseMaxBodyBytes)
}
