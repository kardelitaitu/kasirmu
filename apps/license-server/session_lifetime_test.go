package main

import (
	"testing"
	"time"
)

// Sliding refresh must never push a session past its absolute lifetime:
// a token used daily still dies 30 days after it was issued.
func TestSession_AbsoluteLifetimeCapsSlidingRefresh(t *testing.T) {
	resetRateLimiters()
	store := &otpStore{codes: map[string]*otpCode{}, sessions: map[string]*webSession{}}
	store.createSession("hash-abs", "tenant-abs")

	store.mu.Lock()
	sess := store.sessions["hash-abs"]
	if sess == nil {
		store.mu.Unlock()
		t.Fatal("session not stored")
	}
	// Simulate a session issued 29 days ago, refreshed ever since.
	sess.createdAt = time.Now().Add(-29 * 24 * time.Hour)
	sess.absoluteExpiresAt = sess.createdAt.Add(webSessionAbsoluteLifetime)
	sess.expiresAt = time.Now().Add(time.Hour)
	store.mu.Unlock()

	store.touchSession("hash-abs")

	store.mu.Lock()
	got := store.sessions["hash-abs"].expiresAt
	abs := store.sessions["hash-abs"].absoluteExpiresAt
	store.mu.Unlock()
	if got.After(abs) {
		t.Errorf("touch extended expiry %v past absolute cap %v", got, abs)
	}

	// Past the absolute cap the session is dead even if the sliding
	// expiry is still in the future.
	store.mu.Lock()
	store.sessions["hash-abs"].absoluteExpiresAt = time.Now().Add(-time.Minute)
	store.sessions["hash-abs"].expiresAt = time.Now().Add(time.Hour)
	store.mu.Unlock()
	if tenant := store.getSession("hash-abs"); tenant != "" {
		t.Errorf("session past absolute lifetime must be refused, got tenant %q", tenant)
	}
}

// A non-positive or absurd OZ_WEB_SESSION_TTL must never produce a
// never-expiring (or instantly-dead) session: runtime falls back to the
// default, and production boot validation refuses it outright.
func TestWebSessionTTL_InvalidValuesRefused(t *testing.T) {
	for _, v := range []string{"0", "0s", "-1h", "not-a-duration", "9999h"} {
		t.Setenv("OZ_WEB_SESSION_TTL", v)
		if got := webSessionTTL(); got != defaultWebSessionTTL {
			t.Errorf("OZ_WEB_SESSION_TTL=%q: got %v, want default %v", v, got, defaultWebSessionTTL)
		}
		t.Setenv("OZ_PRODUCTION", "1")
		if err := verifyWebSessionConfig(); err == nil {
			t.Errorf("OZ_WEB_SESSION_TTL=%q in production: boot validation must refuse", v)
		}
		t.Setenv("OZ_PRODUCTION", "")
	}
	t.Setenv("OZ_WEB_SESSION_TTL", "48h")
	if got := webSessionTTL(); got != 48*time.Hour {
		t.Errorf("valid TTL 48h: got %v", got)
	}
	t.Setenv("OZ_PRODUCTION", "1")
	if err := verifyWebSessionConfig(); err != nil {
		t.Errorf("valid TTL in production must pass boot validation: %v", err)
	}
	// Unset TTL in production is fine (default applies).
	t.Setenv("OZ_WEB_SESSION_TTL", "")
	if err := verifyWebSessionConfig(); err != nil {
		t.Errorf("unset TTL in production must pass boot validation: %v", err)
	}
}
