//go:build ignore

package main

import (
	"fmt"
	"net/http"
	"os"
	"time"
)

// Small Go binary used as Docker HEALTHCHECK command.
// Pings GET /api/health and exits with 0 on success, 1 on failure.
// This replaces the curl-based healthcheck, eliminating curl from
// the runtime image and providing more precise health information.
//
// Usage:
//
//	go run apps/license-server/healthcheck.go [url]
//
// Default url: http://localhost:8080/api/health
func main() {
	url := "http://localhost:8080/api/health"
	if len(os.Args) > 1 {
		url = os.Args[1]
	}

	// Same policy as outboundClient in outbound_client.go, inlined
	// because this file is built standalone (//go:build ignore, the
	// Dockerfile compiles healthcheck.go alone) and cannot call the
	// shared helper — keep the two in sync. Never follow a redirect:
	// the probe must report on the configured health endpoint itself,
	// not on whatever origin a Location header names. Never honour
	// HTTP(S)_PROXY from the environment: the probe must reach the
	// server directly, not via a proxy that could answer for it.
	transport := http.DefaultTransport.(*http.Transport).Clone()
	transport.Proxy = nil
	client := &http.Client{
		Timeout:   5 * time.Second,
		Transport: transport,
		CheckRedirect: func(req *http.Request, via []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}

	resp, err := client.Get(url)
	if err != nil {
		fmt.Fprintf(os.Stderr, "HEALTHCHECK FAIL: %v\n", err)
		os.Exit(1)
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		fmt.Fprintf(os.Stderr, "HEALTHCHECK FAIL: status %d\n", resp.StatusCode)
		os.Exit(1)
	}

	fmt.Fprintf(os.Stderr, "HEALTHCHECK OK: status %d\n", resp.StatusCode)
	os.Exit(0)
}
