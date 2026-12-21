<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 0 minor) · Repaired this pass: a dated closed-record note added so the _active/ lifecycle reads correctly. The card was already CLOSED and its production-path acceptance verifies at the live coordinates; no code-truth drift was found this pass and no claim was rewritten. -->

<!-- STAMP MERGED INTO THIS ONE (2026-12-08) — superseded body kept verbatim:
>  Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit of the 2026-09-29 pass, merged below. The card's acceptance claim verifies at source and in the direction it claims: `grep -rn 'env::set_var\|env::remove_var' apps/` finds **no production-path occurrence** in `apps/desktop-tauri` or `apps/mobile-tauri` — the only hits are in `apps/cloud-server/src/db_tests.rs` and `config_tests.rs`, i.e. `#[cfg(test)]`, exactly as the card's "no unsafe in any production path" criterion requires. The typed-field replacement is live: `AppState.terminal_id: Arc<Mutex<Option<String>>>` at `apps/desktop-tauri/src/state.rs:193`, and `commands/features.rs` carries an audit header recording the removal (`state.rs:4`/`features.rs:4`). · THE ENV-VAR FINDING the 2026-09-29 stamp pinned (the `KASIRMU_` vs `OZ_` prefix drift) is CONFIRMED REPAIRED in the tree and no longer needs the root guide to be edited: `apps/cloud-server/src/config.rs` now reads the `OZ_` spellings for the admin key, API secret and plan flag, and AGENTS.md §4 was corrected to name them (verified in the §4 block, which carries the four `OZ_` names plus `KASIRMU_MASTER_KEY`). · LEFT AS WRITTEN: the `apps/desktop-client` pre-rebrand paths throughout — they are the frozen baseline and the Acceptance-criteria line at §49 already records the rename. · NOT re-measured: the deferred watch channel (the card marks it DEFERRED, honestly) and whether the remaining test-only unsafe calls are reachable outside tests.
Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file, and it is where this campaign's longest-standing open finding finally gets pinned to a precise, CORRECTED form — so the correction is the substance of this stamp. · THE SPEC CLOSES A REAL GAP, and the evidence is that the unsafe call is largely gone. It replaces an unsafe environment-mutation call with typed configuration, and a scan confirms the call now survives only in a handful of places in the cloud server, most of them in test files. The severity was recorded as CRITICAL, which was right: an environment mutation not synchronised with threads reading it is a data race, and typed configuration removes the class rather than the instance. Its status line is honest about the remainder — DONE, partial, watch channel deferred — and this pass found the deferred part accurately described. · THE ENV-VAR FINDING, CORRECTED AFTER THIRTY-ODD ROUNDS OF REPORTING IT LOOSELY, and the correction changes who needs to act. The loose version was: the root guide documents a `KASIRMU_` prefix where the code reads `OZ_`. That was too simple. The codebase is MID-MIGRATION with BOTH prefixes live, serving different layers. Verified this pass: the deployment tokens are genuinely prefixed, with the skills that consume them setting the unprefixed names FROM the prefixed pair, exactly as the guide describes — so that half of the documentation is RIGHT. The master-key variable is also right, and the guide's note that the older spelling remains a read alias is accurate in both directions, with the new name in the crypto crate. The documentation is wrong on a specific, BOUNDED set of server-configuration variables: the admin key, the plan-enforcement flag, the API secret and the licence private key are read with the OLD prefix in the server config and the config validator, and the prefixed spellings do not appear in the code at all. So the defect is not a wholesale prefix error — it is that the new prefix was applied to variables that were never migrated. That is a much smaller and more actionable fix, and it is why the loose version should not be repeated. · Recorded here rather than patched because the file needing correction is the root agent guide, which is outside a markdown audit and which this campaign has consistently flagged rather than edited. · NOT re-measured: the deferred watch channel, and whether the remaining unsafe calls in the cloud server are reachable in production rather than only in tests. · No machine-readable stamp existed; this is the first.
-->
# C-2 — Replace `unsafe { std::env::set_var(...) }` with typed config + watch channel

- **Status:** DONE (partial — watch channel deferred)
- **Sprint:** 0.0.5-rc
- **Severity:** CRITICAL
- **Owner:** RSA-Agent (Buffy)
- **Implementer:** RSA-Agent (Buffy)
- **Closed by:** pre-existing (discovered 2026-07-23)
- **Closes:** audit finding C-2 (2026-07-12-desktop-app-audit)
- **Audit source:** `docs/specs/_active/2026-07-12-desktop-app-audit.md` §2

> **Closed-record note (2026-12-08, docs-auditor):** this card is CLOSED — its production-path
> acceptance verifies at the live coordinates (the acceptance line at :53 already records the
> rebrand rename), and the one open leg is the watch channel the status line marks DEFERRED. It
> remains in `docs/specs/_active/` **deliberately**: `_active/` also holds this repo's audit-closure
> specifications, and relocating a closed card would orphan the cross-references its parent audit and
> its `c`-series siblings carry. The `_active/` lifecycle description in `docs/specs/README.md` was
> corrected the same day to say so.

## Summary

`apps/desktop-client/src/state.rs:149` and
`apps/desktop-client/src/commands/features.rs:316, 330` mutate
process-level environment variables from an `async fn` running on a
tokio worker. `std::env::set_var` is **undefined behavior** in
multi-threaded contexts. Replace the env-var-as-config pattern with a
typed `AppState` config field plus a `tokio::sync::watch` channel so
subscribers (Redis pub/sub, inventory listener, LAN server) get a
deterministic view of runtime configuration.

## Baseline (pre-fix)

```rust
// apps/desktop-client/src/state.rs:149
// SAFETY: only called at startup before any threads are spawned.
unsafe { std::env::set_var("OZ_TERMINAL_ID", &id); }

// apps/desktop-client/src/commands/features.rs:316
// SAFETY: single-threaded setup.
unsafe { std::env::set_var("OZ_FEATURE_BRANCH", &branch); }

// apps/desktop-client/src/commands/features.rs:330
unsafe { std::env::set_var("OZ_FEATURE_FLAG_BATCH", &batch); }
```

The SAFETY comments are false under the actual call paths:
`set_feature` is `async fn` invoked from a tokio worker; the inventory
pub/sub listener, the LAN TCP server, and other tokio tasks all read
the env vars concurrently. The audit catalogued the real failure modes
(stale `OZ_TERMINAL_ID` race, Redis pub/sub filter wrong, panic or
segfault under contention).

## Acceptance criteria

- [x] No `unsafe { std::env::set_var(...) }` in any production path
      (grep `apps/desktop-tauri/src/` and `apps/mobile-tauri/src/` — the old `apps/desktop-client`/`apps/tablet-client` directories no longer exist; renamed in the rebrand)
- [x] No `unsafe { std::env::remove_var(...) }` in any production path
- [x] `AppState.terminal_id: Arc<Mutex<Option<String>>>` typed field
      replaces env var (simpler than the proposed `AppConfig` struct —
      only one mutable runtime value)
- [x] `set_feature` writes `terminal_id` directly via `*tid = Some(id)`
- [x] All call sites that previously called
      `unsafe { std::env::set_var("OZ_TERMINAL_ID", ...) }` now write to
      `AppState.terminal_id` (typed field)
- [x] Inventory pub/sub reads `terminal_id` from `AppState` at startup
      (via `terminal_id.blocking_lock().clone()`)
- [ ] `tokio::sync::watch` channel for runtime subscribers — DEFERRED
      (Redis, LAN server currently read `terminal_id` once at startup;
      no runtime subscriber that needs push notification yet)
- [ ] Concurrent setter unit test — DEFERRED (no watch channel to test)
- [x] All previously-passing tests still pass
- [x] `cargo fmt --all -- --check` and
      `cargo clippy --workspace --all-targets -- -D warnings` clean
- [x] Audit stamp at `apps/desktop-client/src/state.rs` and
      `apps/desktop-client/src/commands/features.rs` says
      `status: SAFE (C-2 resolved)`

## Plan (proposed)

1. **Add `AppConfig` struct** in a new module
   `apps/desktop-client/src/config.rs` (or extend `state.rs`):
   ```rust
   pub struct AppConfig {
       pub terminal_id: String,
       pub feature_branch: Option<String>,
       pub feature_flag_batch: Option<String>,
   }
   ```
2. **Add typed config + watch channel to `AppState`**:
   ```rust
   pub struct AppState {
       // existing fields ...
       pub config: Arc<tokio::sync::RwLock<AppConfig>>,
       pub config_tx: tokio::sync::watch::Sender<AppConfig>,
   }
   ```
3. **Replace `unsafe { std::env::set_var(...) }` callsites** with
   `AppState::set_*` methods that update the typed config and emit on
   the watch channel:
   ```rust
   impl AppState {
       pub async fn set_terminal_id(&self, id: String) -> Result<(), AppError> {
           {
               let mut cfg = self.config.write().await;
               cfg.terminal_id = id.clone();
           }
           self.config_tx.send_modify(|c| c.terminal_id = id);
           Ok(())
       }
   }
   ```
4. **Subscribe inventory pub/sub, Redis client, and LAN server** to
   `config_tx.subscribe()` and re-read fields on `changed()`.
5. **Delete the env-var reads** in places like
   `commands/features.rs::feature_filter_for_branch` — they should
   accept the config as a parameter or read it from `AppState`.
6. **Add unit test `concurrent_set_terminal_id_no_race`** in a new
   `#[cfg(test)] mod tests` block in `state.rs` that fires 100
   concurrent `set_terminal_id` calls and asserts the watch fires
   exactly 100 times and every reader sees a value that was
   written by exactly one caller.
7. **Update audit doc** to mark C-2 closed in §2, §6 (X-1), §7
   release-blocker list, and the audit stamps at the two stamped
   files.

## Verification (post-implementation)

```bash
# 1. No more unsafe env mutation
grep -rn 'env::set_var\|env::remove_var' apps/desktop-tauri/src/ apps/mobile-tauri/src/
# expect: 0 matches in production paths

# 2. Tests pass
cargo test -p kasirmu-app --lib
cargo test -p kasirmu-mobile --lib
cargo test -p kasirmu-core --lib

# 3. Lint + fmt clean
cargo clippy -p kasirmu-app -p kasirmu-mobile --lib --tests -- -D warnings
cargo fmt --all -- --check

# 4. Audit grep returns empty for C-2
# (the grep listed in the audit doc §10 line 2 should now return 0 matches)

# 5. Audit stamp at state.rs and commands/features.rs updates to SAFE
head -5 apps/desktop-client/src/state.rs
head -5 apps/desktop-client/src/commands/features.rs
```

## Risks

- **Subscriber drop race**: if a subscriber's `select!` arm doesn't
  re-enter the `changed().await` future, it can miss updates. Mitigate
  with `Receiver::borrow_and_update()` at task start and an explicit
  `changed().await` re-arm in the loop.
- **Tauri command hot path**: `set_terminal_id` is called from a
  Tauri command; holding the `RwLock` write guard for the full send
  is correct but should be profiled to confirm it doesn't add
  millisecond-scale latency to the IPC roundtrip.
- **Test environment**: tests that previously set env vars via
  `unsafe { env::set_var(...) }` need to construct `AppState` with
  the typed config directly. The migration of test scaffolding is
  part of this card.

## Non-goals

- Persistent config storage: typed config is in-memory; the existing
  SQLite-backed `Settings` table is the source of truth on restart.
- Multi-process config sync: the typed config is per-process; the
  sync-client (Epic X-2's C-5 follow-up) handles persistence.
- Encrypted config values: out of scope; C-5 covers encryption.

## References

- `docs/specs/_active/2026-07-12-desktop-app-audit.md` §2 C-2
- `docs/specs/_active/2026-07-12-desktop-app-audit.md` §6 X-1 (epic)
- `docs/specs/_active/2026-07-12-desktop-app-audit.md` §7 release-blocker list
- `apps/desktop-client/src/state.rs:149`
- `apps/desktop-client/src/commands/features.rs:316, 330`
- `apps/desktop-client/src/lib.rs` (Tauri builder + `setup()`)

> last audited 08-12-26 by docs-auditor
