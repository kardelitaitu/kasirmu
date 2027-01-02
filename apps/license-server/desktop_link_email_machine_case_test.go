package main

import (
	"encoding/json"
	"net/http"
	"testing"
)

// authenticateDevice folds machine_id (trim + lowercase) before the
// seat lookup, so a respelled id authenticates as the same device.
// The sync terminal consume registers must use that same folded
// spelling: registering the raw claim mints a second terminal
// identity (and a fresh device secret) for one machine, so rotating
// or revoking the canonical terminal would not reach the variant
// credential. The Google link doors already fold before they store
// the machine id; the emailed-code consume must not be the odd door.
func TestDesktopLinkEmailConsumeRegistersFoldedTerminal(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	_, apiKey := seedLinkDevice(t, app)
	var sent string
	restore := stubOTPEmail(t, &sent)
	defer restore()
	if rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/request", "Bearer "+apiKey,
		`{"machine_id":"mach-1","email":"owner@example.com"}`); rec.Code != http.StatusOK {
		t.Fatalf("request: %d %s", rec.Code, rec.Body.String())
	}

	stub, seen := syncStub(t, http.StatusOK, `{"terminal_id":"mach-1","device_secret":"ds-1"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	rec := doJSON(mux, http.MethodPost, "/api/v1/desktop/link/email/consume", "Bearer "+apiKey,
		`{"machine_id":" MACH-1 ","code":"`+sent+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("consume with respelled machine_id: %d %s", rec.Code, rec.Body.String())
	}
	if seen.body.TerminalID != "mach-1" {
		t.Errorf("sync terminal registered as %q, want folded %q", seen.body.TerminalID, "mach-1")
	}
	var body map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("bad JSON: %v", err)
	}
	terminal, ok := body["terminal"].(map[string]any)
	if !ok || terminal["issued"] != true || terminal["terminalId"] != "mach-1" {
		t.Errorf("terminal = %v, want issued credential for mach-1", body["terminal"])
	}
}
