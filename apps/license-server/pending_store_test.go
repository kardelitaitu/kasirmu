package main

// Tests for the single-use pending-state store (ADR #54).
//
// The store is a security control, not a cache: the desktop link state is
// CLIENT-chosen, so put must be insert-only. A second put for a live state
// is a fixation attempt — a pre-activation caller naming a victim device's
// state must not be able to replace the tenant/verifier/redirect the
// authenticated device recorded under it.

import (
	"sync"
	"testing"
	"time"
)

type pendingTestEntry struct {
	id  string
	exp time.Time
}

func (e *pendingTestEntry) expires() time.Time { return e.exp }

func TestPendingStorePutIsInsertOnlyAgainstStateFixation(t *testing.T) {
	store := newPendingStore[*pendingTestEntry](4)
	victim := &pendingTestEntry{id: "victim-tenant", exp: time.Now().Add(time.Minute)}
	if !store.put("client-chosen-state", victim) {
		t.Fatal("first put must succeed")
	}
	attacker := &pendingTestEntry{id: "attacker-tenant", exp: time.Now().Add(time.Minute)}
	if store.put("client-chosen-state", attacker) {
		t.Fatal("a second put for a live state must be refused, not overwrite it")
	}
	got, ok := store.take("client-chosen-state")
	if !ok || got != victim {
		t.Fatalf("take = (%v, %v), want the original entry", got, ok)
	}
	if _, ok := store.take("client-chosen-state"); ok {
		t.Fatal("take must be single-use")
	}
}

func TestPendingStoreExpiredEntryMayBeReplacedAndExpiredTakeIsRefused(t *testing.T) {
	store := newPendingStore[*pendingTestEntry](2)
	stale := &pendingTestEntry{id: "stale", exp: time.Now().Add(-time.Second)}
	if !store.put("state-a", stale) {
		t.Fatal("put of an already-expired entry is recorded; expiry bites on take/sweep")
	}
	if got, ok := store.take("state-a"); ok || got != nil {
		t.Fatalf("expired take = (%v, %v), want refusal", got, ok)
	}
	if store.len() != 0 {
		t.Fatalf("expired take must still consume the entry, len = %d", store.len())
	}
	if !store.put("state-b", stale) {
		t.Fatal("put state-b")
	}
	fresh := &pendingTestEntry{id: "fresh", exp: time.Now().Add(time.Minute)}
	if !store.put("state-b", fresh) {
		t.Fatal("replacing an EXPIRED entry must succeed")
	}
	if got, ok := store.take("state-b"); !ok || got != fresh {
		t.Fatalf("take state-b = (%v, %v), want the fresh entry", got, ok)
	}
	if _, ok := store.take("never-present"); ok {
		t.Fatal("a missing state must be refused")
	}
}

func TestPendingStoreCeilingRefusesNewStatesButKeepsLiveOnes(t *testing.T) {
	store := newPendingStore[*pendingTestEntry](2)
	live := func(id string) *pendingTestEntry {
		return &pendingTestEntry{id: id, exp: time.Now().Add(time.Minute)}
	}
	if !store.put("s1", live("one")) || !store.put("s2", live("two")) {
		t.Fatal("puts under the ceiling must succeed")
	}
	if store.put("s3", live("three")) {
		t.Fatal("put at the ceiling must be refused")
	}
	if store.len() != 2 {
		t.Fatalf("len = %d, want 2", store.len())
	}
	if got, ok := store.take("s1"); !ok || got.id != "one" {
		t.Fatalf("take s1 = (%v, %v)", got, ok)
	}
	if !store.put("s3", live("three")) {
		t.Fatal("a freed slot must accept a new state")
	}
	store.clear()
	if store.len() != 0 {
		t.Fatalf("clear must drop every pending flow, len = %d", store.len())
	}
	zero := newPendingStore[*pendingTestEntry](0)
	if zero.put("s", live("x")) {
		t.Fatal("a zero-ceiling store must refuse every put")
	}
}

func TestPendingStoreConcurrentPutOfOneStateHasExactlyOneWinner(t *testing.T) {
	store := newPendingStore[*pendingTestEntry](64)
	const racers = 16
	var wg sync.WaitGroup
	wins := make(chan string, racers)
	for i := 0; i < racers; i++ {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			entry := &pendingTestEntry{id: string(rune('a' + i)), exp: time.Now().Add(time.Minute)}
			if store.put("contested-state", entry) {
				wins <- entry.id
			}
		}(i)
	}
	wg.Wait()
	close(wins)
	var winners []string
	for id := range wins {
		winners = append(winners, id)
	}
	if len(winners) != 1 {
		t.Fatalf("exactly one racer may record the state, got %v", winners)
	}
	got, ok := store.take("contested-state")
	if !ok || got.id != winners[0] {
		t.Fatalf("take = (%v, %v), want the sole winner %q", got, ok, winners[0])
	}
}
