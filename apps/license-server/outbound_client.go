package main

import (
	"net/http"
	"sync"
	"time"
)

// outboundClient builds the http.Client for production calls to a fixed
// upstream address (payment APIs, the Google token endpoint, the sync
// service, the Discord webhook, the FX rate endpoint). Every such call
// goes through here so the two dangerous implicit defaults of a bare
// http.Client cannot creep back in at a new call site:
//
//   - Redirects are never followed. CheckRedirect returns
//     http.ErrUseLastResponse, so a 3xx surfaces to the caller as its
//     status instead of being chased: Go copies custom headers to the
//     redirect target and re-sends the body on 307/308, so following
//     one would hand credentials and payloads to whatever origin the
//     Location header names and let that origin answer for the
//     configured upstream. Each caller keeps its own comment naming
//     what a redirect would leak or mint in its case.
//   - Environment proxies are never honoured. A bare client uses
//     http.DefaultTransport, whose Proxy is ProxyFromEnvironment, so
//     an HTTP_PROXY/HTTPS_PROXY in the process environment would
//     silently route these credential-bearing calls through that
//     proxy. The transport here is a clone of http.DefaultTransport
//     (preserving its dial, TLS, idle-connection and HTTP/2 defaults,
//     and leaving the shared default untouched) with Proxy set to nil.
//
// The one production client that cannot call this helper is
// healthcheck.go: it is a standalone //go:build ignore binary built
// from that single file, so it inlines the same policy — keep the two
// in sync.

// defaultOutboundTimeout bounds a call whose caller passed a
// non-positive timeout: in net/http a zero Timeout means NO timeout, so
// a future caller forgetting the argument would pin a goroutine (and a
// credential-bearing request) on a hung upstream forever.
const defaultOutboundTimeout = 10 * time.Second

// sharedOutboundTransport is built once: every caller constructs a
// client per request, and a Transport cloned per call has its own
// connection pool — keep-alive never reuses a connection and each
// abandoned pool leaves idle sockets lingering until its idle timeout.
// The policy (no proxy) is a property of the transport, so one shared
// clone carries it for every client.
var sharedOutboundTransport = sync.OnceValue(func() *http.Transport {
	transport := http.DefaultTransport.(*http.Transport).Clone()
	transport.Proxy = nil
	return transport
})

// outboundClient returns a client with the shared no-proxy transport,
// redirects refused, and a guaranteed-positive timeout.
func outboundClient(timeout time.Duration) *http.Client {
	if timeout <= 0 {
		timeout = defaultOutboundTimeout
	}
	return &http.Client{
		Timeout:   timeout,
		Transport: sharedOutboundTransport(),
		CheckRedirect: func(req *http.Request, via []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
}
