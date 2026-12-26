package main

// Regression tests for the PocketBase generic-API residual: pb_schema.json
// granted any authenticated identity (@request.auth.id != '') full CRUD on
// the core business collections, and PocketBase's default `users` auth
// collection ships with public registration. On a repo-fresh deployment
// that chain exposes the whole licence database through
// /api/collections/{name}/records. All legitimate access is via the Go
// handlers (superuser context); no client uses the generic API as a
// non-superuser. Boot must therefore lock every non-system collection to
// superuser-only (nil rules) and remove/lock the default users collection.

import (
	"testing"

	"github.com/pocketbase/pocketbase/tests"
)

// TestGenericAPILock_FreshBootIsSuperuserOnly imports the embedded schema
// exactly like first boot, runs the lock sweep, and asserts no non-system
// collection is reachable through the generic API by a non-superuser and
// no publicly registerable auth collection remains.
func TestGenericAPILock_FreshBootIsSuperuserOnly(t *testing.T) {
	app, err := tests.NewTestApp()
	if err != nil {
		t.Fatalf("failed to create test app: %v", err)
	}
	defer app.Cleanup()

	if err := ensureCollections(app); err != nil {
		t.Fatalf("ensureCollections: %v", err)
	}
	if err := ensureGenericAPILocked(app); err != nil {
		t.Fatalf("ensureGenericAPILocked: %v", err)
	}

	colls, err := app.FindAllCollections()
	if err != nil {
		t.Fatalf("FindAllCollections: %v", err)
	}
	for _, coll := range colls {
		if coll.System {
			continue
		}
		for _, rule := range []struct {
			name string
			val  *string
		}{{"listRule", coll.ListRule}, {"viewRule", coll.ViewRule}, {"createRule", coll.CreateRule}, {"updateRule", coll.UpdateRule}, {"deleteRule", coll.DeleteRule}} {
			if rule.val != nil {
				t.Errorf("%s.%s = %q, want nil (superuser-only)", coll.Name, rule.name, *rule.val)
			}
		}
		if coll.IsAuth() && coll.CreateRule != nil {
			t.Errorf("auth collection %s is publicly registerable (createRule %q)", coll.Name, *coll.CreateRule)
		}
	}

	// Idempotent: a second sweep is a clean no-op.
	if err := ensureGenericAPILocked(app); err != nil {
		t.Fatalf("second ensureGenericAPILocked: %v", err)
	}
}
