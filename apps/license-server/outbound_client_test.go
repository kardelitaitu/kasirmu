package main

import (
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

// outboundClient is the single construction point for production calls to
// fixed upstream addresses. Two implicit defaults of a bare http.Client
// must never come back: following redirects (a Location header would let
// another origin answer for the configured upstream and, on 307/308,
// receive the re-sent body and custom headers) and ProxyFromEnvironment
// via http.DefaultTransport (an HTTP(S)_PROXY in the process environment
// would silently route credential-bearing calls through that proxy).
func TestOutboundClientPinsNoRedirectAndNoProxy(t *testing.T) {
	// Even with proxy variables set, the client must not consult them.
	// The structural Proxy == nil assertion below is the pin: a
	// functional request to an httptest (loopback) target would bypass
	// an environment proxy anyway, and ProxyFromEnvironment caches the
	// environment, so a hit-count test could pass vacuously.
	t.Setenv("HTTP_PROXY", "http://127.0.0.1:1")
	t.Setenv("HTTPS_PROXY", "http://127.0.0.1:1")
	t.Setenv("http_proxy", "http://127.0.0.1:1")
	t.Setenv("https_proxy", "http://127.0.0.1:1")

	client := outboundClient(3 * time.Second)
	if client.Timeout != 3*time.Second {
		t.Errorf("Timeout = %v, want 3s (the caller's timeout must be preserved)", client.Timeout)
	}
	if client.CheckRedirect == nil {
		t.Fatal("CheckRedirect is nil: redirects would be followed")
	}
	req := httptest.NewRequest(http.MethodGet, "https://upstream.example/", nil)
	if err := client.CheckRedirect(req, nil); !errors.Is(err, http.ErrUseLastResponse) {
		t.Errorf("CheckRedirect = %v, want http.ErrUseLastResponse so the 3xx surfaces to the caller", err)
	}

	transport, ok := client.Transport.(*http.Transport)
	if !ok {
		t.Fatalf("Transport = %T, want *http.Transport cloned from http.DefaultTransport", client.Transport)
	}
	if transport.Proxy != nil {
		t.Error("Transport.Proxy is non-nil: environment proxy settings would be honoured")
	}
	// The transport must be a clone, not the shared default (mutating
	// the default would change every other client in the process) and
	// not a bare Transport{} (which loses the default dial, TLS and
	// HTTP/2 settings).
	def := http.DefaultTransport.(*http.Transport)
	if transport == def {
		t.Error("Transport is http.DefaultTransport itself, want a clone")
	}
	if def.Proxy == nil {
		t.Error("http.DefaultTransport.Proxy was mutated to nil")
	}
	if transport.MaxIdleConns != def.MaxIdleConns || transport.IdleConnTimeout != def.IdleConnTimeout ||
		transport.TLSHandshakeTimeout != def.TLSHandshakeTimeout || transport.ForceAttemptHTTP2 != def.ForceAttemptHTTP2 {
		t.Errorf("transport defaults not preserved from DefaultTransport clone: %+v", transport)
	}
}

func TestOutboundClientSurfacesRedirectWithoutContactingTarget(t *testing.T) {
	targetHits := 0
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		targetHits++
		_, _ = io.WriteString(w, "redirected")
	}))
	defer target.Close()
	redirector := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL, http.StatusTemporaryRedirect)
	}))
	defer redirector.Close()

	resp, err := outboundClient(5 * time.Second).Get(redirector.URL)
	if err != nil {
		t.Fatalf("Get: %v (ErrUseLastResponse must surface the 3xx, not an error)", err)
	}
	defer func() { _ = resp.Body.Close() }()
	if resp.StatusCode != http.StatusTemporaryRedirect {
		t.Errorf("status = %d, want %d", resp.StatusCode, http.StatusTemporaryRedirect)
	}
	if targetHits != 0 {
		t.Errorf("redirect target contacted %d time(s), want 0", targetHits)
	}
}

// TestOutboundClientSharesTransportAndBoundsTimeout pins two resource
// properties: every caller builds a client per request, so the transport
// (and its connection pool) must be shared rather than cloned per call —
// a fresh pool per request defeats keep-alive and leaves idle sockets
// lingering per transport — and a non-positive caller timeout must not
// silently mean "no timeout" for a credential-bearing upstream call.
func TestOutboundClientSharesTransportAndBoundsTimeout(t *testing.T) {
	a := outboundClient(time.Second)
	b := outboundClient(2 * time.Second)
	if a.Transport != b.Transport {
		t.Error("outboundClient clones a new transport per call; connection pooling is defeated")
	}
	if got := outboundClient(0).Timeout; got <= 0 {
		t.Errorf("outboundClient(0).Timeout = %v, want a positive bound (0 means no timeout in net/http)", got)
	}
	if got := outboundClient(-time.Second).Timeout; got <= 0 {
		t.Errorf("outboundClient(-1s).Timeout = %v, want a positive bound", got)
	}
}
