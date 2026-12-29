package main

// Admin add-on mutation stale-snapshot / per-key lock.
//
// handleAddLicenseAddon and handleRemoveLicenseAddon fetched the
// license_keys row with no lock, computed the new addons list from
// that snapshot, then saved the WHOLE record. The activate/renew
// paths mutate the same row (status unused -> activated,
// activated_by) while holding activationLocks for the key, and a
// second add-on mutation computes from the same snapshot — so an
// add-on write racing either one overwrote it with the stale row:
// a just-activated key silently reverted to status=unused (and
// could be activated again), or a concurrently added paid add-on
// vanished from the list while both requests reported success.
// Both handlers must serialize on activationLocks for the license
// key and fetch the row only under that lock, mirroring
// activate/renew. The handlers hold no tenant lock, so taking the
// key lock alone cannot invert the tenant -> key lock order.

import (
	"net/http"
	"strings"
	"testing"
	"time"
)

type addonLockResult struct {
	code int
	body string
}

// TestAddLicenseAddon_SerializesOnKeyLockAndKeepsFreshRow holds the
// per-key lock the way a concurrent activate/add-on writer does,
// asserts the add waits for it, lands an activation plus another
// add-on under the lock, then releases and asserts the add applied
// to the fresh row: new add-on present, concurrent add-on and
// activated status kept (not rewound to the stale snapshot).
func TestAddLicenseAddon_SerializesOnKeyLockAndKeepsFreshRow(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	const key = "OZ-ADDON-LOCK-01"
	seedLicenseKeyWithAddons(t, app, key, "plus", `["priority_support"]`)

	unlock := activationLocks.lock(key)
	done := make(chan addonLockResult, 1)
	go func() {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/license-addons",
			"Bearer secret-admin-key",
			`{"license_key":"`+key+`","addon_id":"advanced_analytics"}`)
		done <- addonLockResult{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("admin add-addon completed (%d: %s) while key lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// An activation and a second add-on land under the lock.
	fresh, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		unlock()
		t.Fatalf("seed key lookup: %v", err)
	}
	fresh.Set("status", "activated")
	fresh.Set("addons", `["priority_support","extra_storage"]`)
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land concurrent write: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", r.code, r.body)
		}
	case <-time.After(10 * time.Second):
		t.Fatalf("admin add-addon did not complete after key lock released")
	}

	got, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("reload key: %v", err)
	}
	if got.GetString("status") != "activated" {
		t.Errorf("status = %q, want activated (fresh activation kept, not stale snapshot)", got.GetString("status"))
	}
	addons := got.GetString("addons")
	for _, want := range []string{"priority_support", "extra_storage", "advanced_analytics"} {
		if !strings.Contains(addons, want) {
			t.Errorf("addons = %s, want %q present (no concurrent add-on lost)", addons, want)
		}
	}
}

// TestRemoveLicenseAddon_SerializesOnKeyLockAndKeepsFreshRow is the
// remove twin: the removal must wait for the key lock and apply to
// the fresh row, keeping a concurrently added add-on and the
// activated status instead of saving the stale snapshot over them.
func TestRemoveLicenseAddon_SerializesOnKeyLockAndKeepsFreshRow(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")
	const key = "OZ-ADDON-LOCK-02"
	seedLicenseKeyWithAddons(t, app, key, "plus", `["advanced_analytics","priority_support"]`)

	unlock := activationLocks.lock(key)
	done := make(chan addonLockResult, 1)
	go func() {
		rec := doJSON(mux, http.MethodDelete, "/api/v1/admin/license-addons",
			"Bearer secret-admin-key",
			`{"license_key":"`+key+`","addon_id":"advanced_analytics"}`)
		done <- addonLockResult{rec.Code, rec.Body.String()}
	}()

	select {
	case r := <-done:
		unlock()
		t.Fatalf("admin remove-addon completed (%d: %s) while key lock held — not serialized", r.code, r.body)
	case <-time.After(300 * time.Millisecond):
	}

	// An activation and another add-on land under the lock.
	fresh, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		unlock()
		t.Fatalf("seed key lookup: %v", err)
	}
	fresh.Set("status", "activated")
	fresh.Set("addons", `["advanced_analytics","priority_support","extra_storage"]`)
	if err := app.Save(fresh); err != nil {
		unlock()
		t.Fatalf("land concurrent write: %v", err)
	}
	unlock()

	select {
	case r := <-done:
		if r.code != http.StatusOK {
			t.Fatalf("expected 200, got %d: %s", r.code, r.body)
		}
	case <-time.After(10 * time.Second):
		t.Fatalf("admin remove-addon did not complete after key lock released")
	}

	got, err := app.FindFirstRecordByData("license_keys", "key", key)
	if err != nil {
		t.Fatalf("reload key: %v", err)
	}
	if got.GetString("status") != "activated" {
		t.Errorf("status = %q, want activated (fresh activation kept, not stale snapshot)", got.GetString("status"))
	}
	addons := got.GetString("addons")
	if strings.Contains(addons, "advanced_analytics") {
		t.Errorf("addons = %s, want advanced_analytics removed", addons)
	}
	for _, want := range []string{"priority_support", "extra_storage"} {
		if !strings.Contains(addons, want) {
			t.Errorf("addons = %s, want %q present (no concurrent add-on lost)", addons, want)
		}
	}
}
