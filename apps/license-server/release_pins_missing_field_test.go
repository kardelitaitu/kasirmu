package main

// A pin-set replacement whose body omits `pins` (or sends it as null)
// must refuse, not clear the channel: an empty accepted set reads as
// Unknown rather than Mismatch, so silently treating a typo'd field
// name as an explicit clear would disable build-integrity pinning for
// the channel while reporting success. An explicit empty array stays
// the documented way to clear a channel.

import (
	"net/http"
	"testing"
)

func TestReleasePins_MissingPinsFieldRefusesAndKeepsSet(t *testing.T) {
	app, mux := dashboardMux(t)
	defer app.Cleanup()
	t.Setenv("OZ_ADMIN_KEY", "secret-admin-key")

	seed := doJSON(mux, http.MethodPost, "/api/v1/admin/release-channels/android/pins",
		lifecycleAdminKey, `{"pins":["`+aPin+`"],"note":"initial pin"}`)
	if seed.Code != http.StatusOK {
		t.Fatalf("seed pins: %d %s", seed.Code, seed.Body.String())
	}

	for _, body := range []string{
		`{"note":"rotation"}`,
		`{"pins":null,"note":"rotation"}`,
		`{"pin":["` + anotherPin + `"],"note":"rotation"}`,
		`{"pins":["` + aPin + `"],"pins":[],"note":"clear"}`,
		`{"pins":["` + anotherPin + `"],"note":"rotation","note":"other"}`,
		`{"pins":["` + anotherPin + `"],"note":"rotation","extra":1}`,
		`{"pins":["` + anotherPin + `"],"note":"rotation"} {"pins":[],"note":"clear"}`,
	} {
		rec := doJSON(mux, http.MethodPost, "/api/v1/admin/release-channels/android/pins",
			lifecycleAdminKey, body)
		if rec.Code != http.StatusBadRequest {
			t.Errorf("body %s: expected 400 for missing pins field, got %d: %s",
				body, rec.Code, rec.Body.String())
		}
	}

	stored, err := loadReleaseChannel(app, "android")
	if err != nil || stored == nil {
		t.Fatalf("expected a stored channel record, err=%v rec=%v", err, stored)
	}
	if pins := acceptedPinsFromRecord(stored); len(pins) != 1 || pins[0] != aPin {
		t.Errorf("stored pins = %v, want unchanged [%s] after refused bodies", pins, aPin)
	}

	// The explicit empty array is still the documented clear.
	rec := doJSON(mux, http.MethodPost, "/api/v1/admin/release-channels/android/pins",
		lifecycleAdminKey, `{"pins":[],"note":"clear channel"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("explicit empty pins: expected 200, got %d: %s", rec.Code, rec.Body.String())
	}
	stored, err = loadReleaseChannel(app, "android")
	if err != nil || stored == nil {
		t.Fatalf("expected a stored channel record, err=%v rec=%v", err, stored)
	}
	if pins := acceptedPinsFromRecord(stored); len(pins) != 0 {
		t.Errorf("stored pins = %v, want empty after explicit clear", pins)
	}
}
