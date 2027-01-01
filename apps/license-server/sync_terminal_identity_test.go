package main

import (
	"net/http"
	"strings"
	"testing"
)

// The sync service is asked to mint a credential for THIS machine
// (terminal_id is the machine id). A 200 naming a different terminal
// must not hand that terminal's device_secret to this device: the
// secret is the sync credential for whatever terminal_id it names,
// so accepting a mismatch crosses the tenant/device boundary the
// registration exists to draw. A whitespace-only secret is the same
// half-credential as a missing one, spelled with padding.
func TestRegisterSyncTerminalRefusesMismatchedIdentity(t *testing.T) {
	for name, body := range map[string]string{
		"other terminal":  `{"terminal_id":"mach-other","device_secret":"ds-other"}`,
		"padded terminal": `{"terminal_id":" mach-1 ","device_secret":"ds-1"}`,
		"blank secret":    `{"terminal_id":"mach-1","device_secret":"   "}`,
		"blank terminal":  `{"terminal_id":"   ","device_secret":"ds-1"}`,
	} {
		stub, _ := syncStub(t, http.StatusOK, body)
		t.Setenv("OZ_SYNC_API_URL", stub.URL)
		t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

		cred, err := registerSyncTerminal("mach-1", "tenant-1")
		if err == nil || cred != nil {
			t.Errorf("%s: cred=%+v err=%v, want refusal with no credential", name, cred, err)
		}
		if payload := terminalPayloadForLink("mach-1", "tenant-1"); payload["issued"] != false {
			t.Errorf("%s: payload = %v, want issued=false", name, payload)
		} else if reason, _ := payload["reason"].(string); strings.Contains(reason, "ds-other") || strings.Contains(reason, "ds-1") {
			t.Errorf("%s: caller-visible reason echoes the refused secret", name)
		}
		stub.Close()
	}

	// Control: the exact identity still registers, so the refusal
	// above is the mismatch, not a broken stub.
	stub, _ := syncStub(t, http.StatusOK, `{"terminal_id":"mach-1","device_secret":"ds-1"}`)
	defer stub.Close()
	t.Setenv("OZ_SYNC_API_URL", stub.URL)
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	cred, err := registerSyncTerminal("mach-1", "tenant-1")
	if err != nil || cred == nil || cred.TerminalID != "mach-1" || cred.DeviceSecret != "ds-1" {
		t.Fatalf("exact identity must register: cred=%+v err=%v", cred, err)
	}
}
