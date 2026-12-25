package main

import (
	"net/http"
	"testing"
)

// Worker BFF egress attribution pins (BFF brief §3.5/§6.1).
//
// Topology once customer auth moves behind the Cloudflare Worker: the
// browser's spoofable X-Forwarded-For is discarded by the Worker, which
// sets X-Forwarded-For to the edge-observed CF-Connecting-IP (the real
// client, single entry) before fetching the licence origin. From there
// the existing edge + Caddy hops apply. Two downstream shapes are
// possible and they need different LICENSE_TRUSTED_HOPS:
//
//   - pass-through (measured locally): the single real-client entry
//     arrives unchanged; any hop count clamps to it. Distinct clients
//     keep distinct limiter buckets at the default hops=2.
//   - appending: edge appends the Worker egress, Caddy appends the
//     edge, so the chain is [client, worker, edge] and the client sits
//     3 hops from the right. At hops=2 every BFF client collapses onto
//     the Worker egress bucket — the one-bucket outage shape. That
//     shape requires LICENSE_TRUSTED_HOPS=3, verified against the
//     [client-ip] observer log lines before BFF cutover (DEPLOY.md).
//
// These tests pin both shapes and the spoof cases so the cutover
// decision is made against evidence, not discovered in production.
func TestNormalizeClientIP_WorkerEgressPassThrough(t *testing.T) {
	// Worker overwrote any browser-supplied XFF with CF-Connecting-IP;
	// downstream hops pass the single entry through.
	for _, client := range []string{"203.0.113.10", "198.51.100.77"} {
		h := http.Header{}
		h.Set("X-Forwarded-For", client)
		if got := normalizeClientIP(h, "127.0.0.1", 2); got != client {
			t.Errorf("pass-through worker egress: got %q, want client %q", got, client)
		}
	}
}

func TestNormalizeClientIP_WorkerEgressAppendingNeedsThreeHops(t *testing.T) {
	// [client, worker egress, edge]: client is 3 hops from the right.
	h := http.Header{}
	h.Set("X-Forwarded-For", "203.0.113.10, 192.0.2.55, 10.0.0.2")
	if got := normalizeClientIP(h, "127.0.0.1", 3); got != "203.0.113.10" {
		t.Errorf("appending worker egress at hops=3: got %q, want client 203.0.113.10", got)
	}
	// Pin the hazard: at the direct-traffic default hops=2 the same
	// chain resolves to the Worker egress, collapsing every BFF client
	// into one limiter bucket. If this assertion ever changes, the
	// DEPLOY.md cutover guidance must change with it.
	if got := normalizeClientIP(h, "127.0.0.1", 2); got != "192.0.2.55" {
		t.Errorf("appending worker egress at hops=2: got %q, want worker egress 192.0.2.55 (documented collapse)", got)
	}
	// Distinct clients behind the same Worker egress stay distinct at
	// hops=3.
	hB := http.Header{}
	hB.Set("X-Forwarded-For", "198.51.100.77, 192.0.2.55, 10.0.0.2")
	if normalizeClientIP(h, "127.0.0.1", 3) == normalizeClientIP(hB, "127.0.0.1", 3) {
		t.Error("distinct BFF clients collapsed onto one key at hops=3")
	}
}

func TestNormalizeClientIP_WorkerEgressSpoofResistance(t *testing.T) {
	// A browser-spoofed XFF never reaches this server through the BFF:
	// the Worker replaces it with CF-Connecting-IP. The shapes that can
	// arrive are therefore only the two above. Direct-to-licence spoof
	// attempts prepend entries; with an appending edge the forged entry
	// sits left of the hop-correct position and is ignored.
	h := http.Header{}
	h.Set("X-Forwarded-For", "6.6.6.6, 203.0.113.10, 10.0.0.2")
	if got := normalizeClientIP(h, "127.0.0.1", 2); got != "203.0.113.10" {
		t.Errorf("forged prepend on direct path: got %q, want real client 203.0.113.10", got)
	}
	// Garbage entries never shift the hop walk.
	h.Set("X-Forwarded-For", "garbage, 203.0.113.10, 192.0.2.55, 10.0.0.2")
	if got := normalizeClientIP(h, "127.0.0.1", 3); got != "203.0.113.10" {
		t.Errorf("garbage-prefixed worker chain: got %q, want 203.0.113.10", got)
	}
	// CF mode is NOT the BFF answer: on the Worker-to-licence hop,
	// CF-Connecting-IP names the Worker egress, not the browser. Pin
	// that cf mode would key on egress so nobody flips it as a fix.
	t.Setenv("LICENSE_CLIENTIP_MODE", "cf")
	h.Set("CF-Connecting-IP", "192.0.2.55")
	h.Set("X-Forwarded-For", "203.0.113.10, 192.0.2.55, 10.0.0.2")
	if got := normalizeClientIP(h, "127.0.0.1", 3); got != "192.0.2.55" {
		t.Errorf("cf mode on worker hop: got %q, want egress 192.0.2.55 (documented non-fix)", got)
	}
}
