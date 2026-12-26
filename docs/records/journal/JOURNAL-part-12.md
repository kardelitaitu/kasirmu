# Engineering Journal - part 12

**Continues [part 11](JOURNAL-part-11.md) from 2026-12-25.** Part 11 was frozen at 1867 lines under the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends on 2026-12-25; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index is [JOURNAL.md](JOURNAL.md).

---

## 2026-12-25 — Journal rotation: part 11 frozen, part 12 opened

**Problem:** Part 11 reached 1867 lines, within 150 of the 2,000-line cap, with lanes appending uncommitted.
**Solution:** Froze part 11 with an explicit sweep of all lanes' finished entries, opened part 12 as the live append surface, updated the journal index. Part 12 is not budget-allowlisted.
**Commits:** rotation commit named in close-out report.

## 2026-12-25 — PR #147 repair round 5 (PR manager lane)
Run 51771879492 Static Gates died at cite-lines (reporting README
startup_tests :535->:547, already fixed by the doc-audit H1 sweep).
Full local pre-clear: all 130 static-gates steps run in order
(123 pass / 4 fail / 3 CI-only skips) plus the 20-step ci-docs-drift job.
Five repairs landed patch-apply + pathspec (staged 7 throughout):
register-hygiene self-test derives baselines from constants; root
allowlist gains README-bahasa.md + SECURITY.md; csp-hashes invokedAsMain
guard; verify-otp cite :769->:863; gate matrix regenerated.
Core/shell/comment-citation/write-transactions budgets held in sequence.
Pushed for verdict; loop until full green.

## 2026-12-25 — Noise transport: truncation no longer reads as clean EOF

**Problem:** `noise.rs` had no sibling test file; `PeerTx::read_line`/`send_line` and `handshake_timeout` were uncovered. Worse, `read_frame` collapsed every EOF into `UnexpectedEof`, so a peer vanishing mid-frame — partial length header or truncated payload — and a zero-length transport frame all surfaced from `PeerTx::read_line` as `Ok(None)`, indistinguishable from a clean disconnect in the peer log. `write_frame` also had no size guard, so the codec could emit a frame its own reader refuses (unreachable from current callers, whose snow output is capped, but the invariant belonged to the codec).
**Solution:** New `crates/kasirmu-lan/src/noise_tests.rs` (42 tests, duplex + loopback only) pinning exact error kinds across the frame codec (exactly-max vs max+1 header refused before payload, zero-length frame, clean vs partial EOF), initiator/responder garbage/EOF/tamper at every handshake step (including the 5s silent-peer `TimedOut`), the bounded plain line (at-cap accepted, cap+1 refused, EOF-partial returned, invalid UTF-8 lossy-pinned), and `PeerTx` over loopback (plaintext cap 65519 ok / 65520 refused, tampered/garbage/short/non-UTF8 frames refused). Six tests failed Red first (partial header, truncated payload, truncated msg1, empty frame, mid-frame EOF, oversized write — the last by blocking, now timeout-guarded). Minimal fix in `noise.rs`: clean EOF before the first header byte stays `UnexpectedEof`; EOF inside a frame, an empty transport frame, and an oversized `write_frame` payload are `InvalidData`. The sole `read_line` caller already branches `Ok(None)` vs `Err` (both disconnect), so behaviour change is confined to the log distinction. Mutation-proved: `len > MAX` → `>=` killed by the exactly-max test; decrypt-failure → `Ok(None)` killed by the tampered-ciphertext test; both reverted hash-identical.
**Commits:** `df8d85cc7` fix(lan): truncated noise frames are not clean EOF (pathspec, `noise.rs` + `noise_tests.rs` only; journal left uncommitted).
**Test counts:** `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test noise_` 57/57 passed (42 new + existing lib/client noise tests), rustfmt check clean, pre-commit hook green. One deliberate 5s test (silent-peer handshake timeout — no seam to shorten the const).
**Remaining risks / follow-ups:** Plain-path invalid UTF-8 is lossy-decoded by design (pinned, not refused) — the JSON layer above rejects the replacement characters. Msg1's ephemeral key is unauthenticated by the XX pattern, so a flipped msg1 byte only fails later at msg2/msg3 MAC checks. Coverage estimate: noise.rs uncovered lines drop from 58 to roughly the unreachable builder-error branches; lan crate roughly +3–4 points toward the 85 target (not re-measured this slice).

## 2026-12-25 — instance-guard coverage: Unusable refusal, volume_dir, storage threshold

**Problem:** platform-instance-guard sat at 58/75 (77.33%) against the 85 platform-API floor, with file_lock.rs (21/33) and storage.rs (32/37) carrying the uncovered lines. The open-error arm of try_lock_exclusive was untested, so nothing pinned Unusable against Held; the live disk-space tests were all working-directory-relative, so a volume_dir that always answered the current directory passed them; and the 500 MiB threshold boundary was untestable without filling a disk. acquire() on non-Windows platforms was accepted as either variant.
**Solution:** Characterization tests, mutation-proven. Unopenable lock paths (a directory, a missing parent, a regular file where a parent would be) now assert Unusable naming the path and the open failure, never Held — swapping the open-error arm to Held fails the test. acquire() is pinned to Acquired under cfg(not(windows)); swapping it to AlreadyRunning fails. volume_dir is asserted directly against a scratch directory (existing dir/file to themselves, missing leaf and nested missing tail to the nearest existing ancestor, empty and bare-missing-relative to the current directory, root to itself); the always-current-directory mutant fails. The low-storage decision was extracted into a pure storage_is_low with semantics preserved exactly, pinning strictly-below-is-low at the threshold boundary; mutating the comparison or the error arm fails. The error arm still reads an unmeasurable volume as not low: that fail-open choice is pinned as current behaviour, explicitly not endorsed, because is_storage_low has no caller outside this crate today and whoever wires it up should decide deliberately whether unmeasurable should warn.
**Commits:** 65bbf2e09 (test(instance-guard): pin Unusable refusal and non-Windows acquire), 4784fa4d8 (test(instance-guard): pin volume_dir resolution and storage threshold). Neither pushed.
**Test counts:** platform-instance-guard 12 tests after the first slice, 15 after the second, all passing via scripts/tests/test-tdd.sh -p platform/instance-guard (filtered runs for unopenable, test_acquire_general, volume_dir, storage_low_decision, empty_path, plus full-crate runs before each commit); rustfmt --check clean on the four touched files. Five mutations run and killed, each reverted hash-identical (sha256 verified before/after): open-error Unusable to Held, non-Windows Acquired to AlreadyRunning, volume_dir always-current-directory, threshold comparison flipped to inclusive, fail-open error arm flipped to true.
**Remaining risks / follow-ups:** Canonical coverage was not re-measured in this lane (the shared llvm-cov protocol is sequential and workspace-wide); the estimated gain is roughly +5 to +7 covered lines, around the +6 needed for 85, and needs a canonical re-measure to confirm. Still uncovered by construction: the flock-failure arm of try_lock_exclusive and the statvfs/CString error arms, which no portable test input reaches now that volume_dir resolves to an existing ancestor. The is_storage_low fail-open question and its dead-API status remain open for whoever wires it up.

## 2026-12-25 — LAN forwarder: blank PSK no longer unlocks a non-loopback bind

**Problem:** `LanEventForwarder::run()` refused a non-loopback bind only when the PSK was `None`. `Some("")` or a whitespace-only PSK bound externally behind noise keys derived deterministically from the PSK string (`noise_psk_bytes`/`noise_static_secret` are plain SHA-256 of it), so the "secret" was publicly reproducible by anyone on the LAN — contradicting the documented contract that `0.0.0.0` is refused unless a *non-empty* `lan_server.psk` is set (crate README + lib docs). The desktop caller already classified blank as unset via `Settings::lan_psk_state`, so production was mitigated at that one call site; the crate boundary itself — the layer LAN-A deliberately put the bind check in so callers cannot compare wrongly — still accepted the blank. The loopback classifier also granted its exemption on a host prefix: `[::1]garbage` classified as loopback (the subsequent bind would have failed, so no exposure, but the exemption should not be earned by a malformed address).
**Solution:** Extracted the pure predicate `bind_must_be_refused(bind_addr, psk)` and wired `run()` to it: a non-loopback bind now requires a usable PSK — present and non-blank, with blankness mirroring `lan_psk_state` exactly (`trim().is_empty()` counts as unset; a set value is used untrimmed, so `" secret "` still derives the peer's key). Loopback behaviour is deliberately unchanged: no-PSK loopback still serves plain JSON confined to the host, and blank-PSK loopback still runs the peer handshake as before. The classifier fails closed on malformed suffixes/ports (`[::1]garbage`, `[::1]:garbage`, `localhost:garbage`, `localhost.`, leading-space and shorthand forms); `LOCALHOST` and the full 127/8 range (`127.0.0.2`) remain loopback. Red first: both new tests failed on the extracted-but-unfixed predicate/classifier (`0.0.0.0:9180 with psk Some("") must be refused`; `[::1]garbage must NOT count as loopback`). Mutation-proved: reverting the blank gate to `is_some()` and removing the bracket-suffix validation each failed exactly the new test, with hash-identical restore (`f08c124e…`) after each. No test binds a non-loopback address; the refusal seam is the pure predicate.
**Commits:** `d825d0c03` fix(lan): refuse non-loopback bind behind a blank PSK (pathspec: `crates/kasirmu-lan/src/lib.rs`, `crates/kasirmu-lan/src/lib_tests.rs` only; not pushed).
**Test counts:** 3 new tests (`bind_must_be_refused_for_blank_psk_on_non_loopback`, `bind_addr_is_loopback_classifier_edges_fail_closed`, `run_returns_promptly_on_bind_conflict`); `test-tdd.sh -p crates/kasirmu-lan --test bind_` 4/4 pass immediately before commit; rustfmt clean. Coverage not re-measured; estimated lib.rs uncovered 11 → ~5–7 (new predicate/classifier arms and the bind-error arm are covered; the `run()` refusal arm itself remains uncovered by design).
**Remaining risks:** `run()` still returns `()` — refusal and bind-conflict are log-only and unobservable to the caller (the bind-conflict return is now pinned by test). API follow-up, deliberately not done here to avoid breaking callers outside this slice: return a `Result`/status from `run()` (or a fallible constructor) so the desktop shell can surface "LAN forwarder not serving" instead of silently running without it. A blank PSK on loopback still derives known keys, confined to the host by the bind; refusing or normalising it there is a separate behaviour decision.

## 2026-12-25 — LAN client stub-server matrix: bounded plain reads, honest backoff

**Problem:** `client.rs` sat at 121/176 covered lines with the refusal paths untested, and two suspected bugs were real. (1) The plain client read its discovery and steady-state lines with unbounded `read_line` — a peer that never sent a newline grew the buffer without limit, even though the server side already caps plain lines via `read_bounded_line`. (2) Reconnect backoff reset on bare TCP connect, before the Noise handshake, so a refusing or wrong-PSK peer was redialled at a fixed 200 ms forever (measured 8 attempts in 1.6 s against an instantly-refusing stub).
**Solution:** New `crates/kasirmu-lan/tests/client_stub_tests.rs` (19 tests, raw `TcpListener` on `127.0.0.1:0` only, all waits timeout-bounded): plain discovery fields, ping/empty skipping, malformed/event-first/ping-first/empty-first first lines, EOF reconnect + re-discovery, plain uplink trim + async send, bounded uplink queue (256, then `Full`), stop-never-reconnects; Noise refusals (garbage msg2, oversized msg2 header, close after msg1, empty-string PSK still selects Noise) all redial instead of hanging; a full Noise responder stub pins malformed-discovery swallow (unlike plain mode, no raw fallback), ping/empty frame skipping, uplink decrypt, bad-ciphertext and invalid-UTF8 drops; `LanEvent::parse` matrix over all KDS variants, CRDT, malformed/unknown/truncated typed lines falling back to exact-text `RawJson`. Three tests failed Red first (both oversized-line drops, backoff growth). Minimal fix in `client.rs` only: plain reads go through `read_bounded_line` (EOF before discovery is now an immediate `UnexpectedEof`), and backoff resets only once a connection proves itself (discovery answered / steady-state frame seen, conveyed via an out-parameter so established-then-dropped also resets — pinned by its own timing test). Mutation-proved: dropping the plain ping filter and swallowing a malformed discovery line each killed their test; both reverted hash-identical (sha256 `f120139c…`).
**Commits:** `28697261a` fix(lan): bound plain client reads, backoff only resets once established (pathspec, `client.rs` + `client_stub_tests.rs` only; journal left uncommitted).
**Test counts:** `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test client_stub` 19/19 passed; existing `--test lan_client` 3/3; rustfmt check clean on both files; pre-commit hook green. Two timing tests observe the client's own backoff via accept counts (~1.6 s each).
**Remaining risks / follow-ups:** The plain discovery read and the Noise discovery-frame read still have no timeout and do not observe shutdown — a silent-but-connected peer parks the client task past `stop()` until it speaks or drops (pinned indirectly, not fixed: needs a select/timeout decision shared with the handshake timeout const). Empty-string PSK is pinned as Noise-selected, not refused — whether config validation should reject it belongs to the settings layer. Coverage estimate: most of `client.rs`'s 55 uncovered lines are now exercised (refusal, fallback and uplink branches); lan crate gains roughly +2–3 points toward the 85 target (not re-measured this slice).

## 2026-12-25 — LAN sync pure boundaries: zero TTL, empty identity, stale snapshots

**Problem:** The sync modules (`handlers`, `table_sync`, `kds_sync`, `crdt_sync`, `replay`) carried uncovered pure boundaries, and four of them were wrong. A wire-supplied `lease_ttl_ms: 0` returned `Ok` for a lease expired at the grant instant (`expires_at == now`, readers filter `expires_at > now`), so the holder believed it owned the table while peers saw it free. An empty `device_id` was a real identity: `subscription_from_wire` kept `Some("")`, a discover refinement erased the hello identity into `""`, and `ReplayKey::from_subscription` keyed every such peer into one shared `Device("")` offline queue each could drain from the others. A snapshot key baked into the static discovery payload was served as live to an opting peer whenever the matching provider was missing or mismatched. `delta_belongs_to_store` treated `Some("")` as a tenant named empty, refusing legacy batches (both production callers filter empties first, so this was defence-in-depth, not a live refusal).
**Solution:** Red first: seven new tests failed on the unfixed code (zero TTL, empty tenant, empty device in wire/refinement/replay, stale keys, provider mismatch); the pinning tests passed as characterization. Fixes are boundary-local: zero TTL takes `DEFAULT_TABLE_LEASE_TTL_MS` like a missing field; empty tenant counts as unstamped; empty device id is no identity at the wire, refinement, and replay-key boundaries (address-queue fallback); opted-in discovery snapshots strip any baked-in key before injecting, while unrequested snapshots and non-opting peers keep byte-identical legacy payloads. Deliberately pinned, not fixed: `release` of an expired-but-unpruned lease returns `true` — it carries no clock, callers ignore the boolean and broadcast either way, and changing the signature reaches outside this slice. New `handlers_tests.rs` covers all five handle factories, `handler_type`, verbatim `broadcast`, and no-receiver firing; table/kds/crdt/replay tests pin force_release, exact-expiry, renewal, missing-field default, tag/event names, and eviction counts.
**Commits:** `0d49dd61c` test(lan): pin handler factories, broadcast, handler types; `aa13c6b7d` fix(lan): default a zero table-lease TTL; `11d791ce4` fix(lan): treat an empty CRDT tenant as unstamped; `fda8c801f` fix(lan): drop stale discovery snapshots for opting peers; `ceab84cca` fix(lan): empty device id falls back to address replay queue. Pathspec only, not pushed; journal left uncommitted with the other lanes' entries.
**Test counts:** 17 new tests. Module runs immediately before committing, via `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test <module>::tests`: handlers 2/2, table_sync 12/12, crdt_sync 5/5, kds_sync 38/38, replay 12/12. Four mutations across four files each killed exactly its test (zero-TTL condition, tenant filter, stale-key removal, replay empty filter), restored hash-identical (sha256 verified) and re-passed. rustfmt clean on touched files; pre-commit hook green on all five commits.
**Remaining risks:** Coverage not re-measured (canonical llvm-cov is sequential/workspace-wide); estimated gain is most of the handlers 23, table 15, kds 14, crdt 11, and replay 8 uncovered lines at baseline, roughly +55–65 covered lines in the crate. Whitespace-only device ids/tenants are still treated as real values (only empty is normalised, matching the callers' existing `is_empty` filters). A stale snapshot key for an unrequested snapshot remains in the payload by design, as legacy content.

## 2026-12-25 — LAN peer identity/discover matrix: empty device_id binds nothing

**Problem:** `peer.rs` was the lan crate's largest uncovered file (221/332 lines) and its pure decision surface — `uplink_identity_claims`, `dispatch_uplink`, `is_uplink_line`, `DiscoverMsg` — had no direct tests. Writing the matrix exposed an inconsistency: an empty `device_id` already spelled "no claim" in identity claims and "unbound" in dispatch, but subscription building treated `Some("")` as a presented identity. A bare `{"op":"discover","device_id":""}` manufactured a subscription instead of staying legacy, a refinement discover with an empty id erased an identity bound earlier (merge only preserves on `None`), and offline replay keyed by a shared `Device("")` queue that every empty-id peer would drain and fill.
**Solution:** New `crates/kasirmu-lan/src/peer_tests.rs` (24 tests): every claim field alone/all/reversed-wire-order, absent/null/empty vs non-string (number/bool/array/object) per field, non-object/malformed/trailing-garbage lines, nested/case-variant/duplicate-key/whitespace-only claims, CRDT batch items (foreign origin, non-array batch, non-object items, non-string item origin, non-origin fields ignored), dispatch bound/unbound/empty-bound/whitespace-bound across all fields plus batch smuggling and malformed-never-reaches-handler, exact uplink prefixes vs whitespace/key-order/case spellings, and `DiscoverMsg` defaults/full/malformed-field-types/other-op parsing. Two tests failed Red first (empty-id subscription manufactured; bound identity erased to `Some("")`). Minimal fix in `peer.rs` only: both discover branches now build the subscription via `subscription_from_discover`, which normalises an empty `device_id` to `None` at the single ingestion point, so subscription, identity binding and replay key agree. Non-array `batch` and nested claims were pinned as-is: the CRDT wire type rejects a non-array batch downstream, and handlers read the same top-level fields the gate checks.
**Commits:** `3a63c9614` fix(lan): empty discover device_id binds no identity (pathspec, `peer.rs` + `peer_tests.rs` only; journal left uncommitted).
**Test counts:** Red 22 pass / 2 fail (the empty-id pair); Green `bash scripts/tests/test-tdd.sh -p crates/kasirmu-lan --test peer::tests` 24/24. Mutation-proved, both restored hash-identical (`0df7606e…`): empty claim pushing a claim killed by 4 tests; batch items ignored killed by 6 tests. rustfmt check clean; pre-commit hook green. Two earlier test-tdd attempts were blocked by other lanes' in-flight files (untracked integration test, then a `crdt_sync.rs` lifetime error), not by this slice.
**Remaining risks:** Coverage not re-measured this slice; estimate +55–70 covered lines in `peer.rs`, lan roughly 1069→~1130/1375 (~82%, target 85), remaining peer gap mostly the `handle_peer` socket phases. A whitespace-only device id is still a presented identity everywhere (pinned, consistent with claims). `subscription_from_wire`/`ReplayKey::from_subscription` in their own modules still accept `Some("")` if a future caller bypasses the discover ingestion point.

## 2026-12-25 — Final verification: instance-guard and lan both clear 85

**Problem:** The instance-guard and lan coverage batches landed slice by slice without a canonical re-measure, so neither crate's position against the 85 platform-API target was evidence. Baselines: platform-instance-guard 58/75 (77.33%), kasirmu-lan 1069/1375 (77.75%).
**Solution:** Final verification at HEAD `3a63c9614`, serialized under the sync-lane lock, dev profile with `CARGO_PROFILE` unset, crate paths clean (unrelated in-flight files in the license-server, foundation, superseded-docs, and journal paths were left undisturbed). Full suites via `cargo nextest run -p <crate> --all-features`: platform-instance-guard 15 passed / 0 failed / 0 skipped; kasirmu-lan 215 passed / 0 failed / 0 skipped. Canonical measurement (`cargo llvm-cov clean --profraw-only` before each run, `cargo llvm-cov -p <crate> --all-features --json --summary-only`), twice per crate: the first pair read platform-instance-guard 69/109 (63.30%, regions 91/150 = 60.67%) and kasirmu-lan 1293/1471 (87.90%, regions 1916/2214 = 86.54%), identical across both runs. The instance-guard denominator was a stale-object phantom, not a regression: covered lines had risen 58 to 69 while the denominator had grown 75 to 109, storage.rs alone read 36/71 against a 172-line file whose current code accounts for 40 denominator lines, and the full JSON carried a second, older crate hash whose `volume_dir`/`imp::get_disk_space`/`is_storage_low` functions sat at pre-extraction line spans (comment lines included) with count 0. Per the stale-object protocol in `scripts/coverage-floors.json`, a full `cargo llvm-cov clean` was run in a quiet window (no cargo processes running) under the same lock and both crates were re-measured twice: platform-instance-guard 69/78 (88.46%, regions 91/101 = 90.10%, functions 10/11) and kasirmu-lan 1293/1471 (87.90%, regions 1916/2214 = 86.54%, functions 163/188), identical denominators and covered counts in both runs, and covered lines unchanged from the phantom run for both crates — the clean removed 31 stale denominator lines from instance-guard (storage.rs 71 to 40) and none from lan. Both crates clear the 85 target; no further slice is needed for either.
**Commits:** instance-guard `65bbf2e09` test(instance-guard): pin Unusable refusal and non-Windows acquire; `4784fa4d8` test(instance-guard): pin volume_dir resolution and storage threshold. Lan `df8d85cc7` fix(lan): truncated noise frames are not clean EOF; `d825d0c03` fix(lan): refuse non-loopback bind behind a blank PSK; `28697261a` fix(lan): bound plain client reads, backoff only resets once established; `0d49dd61c` test(lan): pin handler factories, broadcast, handler types; `aa13c6b7d` fix(lan): default a zero table-lease TTL; `11d791ce4` fix(lan): treat an empty CRDT tenant as unstamped; `fda8c801f` fix(lan): drop stale discovery snapshots for opting peers; `ceab84cca` fix(lan): empty device id falls back to address replay queue; `3a63c9614` fix(lan): empty discover device_id binds no identity. This verification added no commits; the journal entry is left uncommitted.
**Test counts:** Full suites as above (15/15 and 215/215, 0 skipped); each llvm-cov run also executed its crate suite green (15 and the lan binaries respectively). Per-file uncovered, descending — instance-guard: file_lock.rs 5 (28/33), storage.rs 4 (36/40), single_instance.rs 0 (5/5). Lan: peer.rs 108 (231/339), noise.rs 24 (237/261), client.rs 13 (177/190), kds_sync.rs 10 (187/197), replay.rs 8 (167/175), lib.rs 6 (141/147), table_sync.rs 6 (82/88), handlers.rs 2 (46/48), crdt_sync.rs 1 (25/26).
**Bugs fixed in the batch:** truncated/empty Noise frames and oversized writes no longer read as clean EOF; a blank PSK no longer unlocks a non-loopback bind and the loopback classifier fails closed on malformed suffixes/ports; plain client reads are bounded and reconnect backoff resets only once a connection is established; a zero table-lease TTL defaults instead of granting an already-expired lease; an empty CRDT tenant counts as unstamped; stale baked-in discovery snapshot keys are no longer served as live to opting peers; an empty device id binds no identity at discover ingestion, wire subscription, refinement, or replay keying (no shared empty-id replay queue). Instance-guard was characterization: Unusable vs Held, non-Windows acquire, volume_dir ancestor resolution, and the 500 MiB threshold boundary are pinned, with the storage_is_low extraction preserving semantics exactly.
**Remaining risks:** peer.rs remains the lan crate's largest uncovered file (108 lines, mostly the handle_peer socket phases) and file_lock.rs the instance-guard remainder (the flock-failure arm); both crates clear 85 without them. Whitespace-only device ids/tenants are still presented values everywhere, pinned consistently. The is_storage_low fail-open error arm and the log-only `run()` refusal remain deliberate open decisions for whoever wires those APIs up. The phantom denominator is a reminder that profraw-only cleans do not evict stale objects after code moves: a denominator that grows while covered lines also grow, or per-file denominators implausible against file size, should trigger the full-clean protocol before any floor decision.

## 2026-12-25 — Post-merge doc round + hashless-entry correction

**Problem:** PR #147 merged to main; branch/ruleset doc claims stale, ADR48/18
stale batch owed, advisory accusations 12 with 0 true, 44 hashless Commits
paragraphs across parts 10-12 (not 17; that counted part 11 only).
**Solution:** Post-merge sync 5716ef4df (ruleset required contexts verified
via gh api; counts re-measured; deploy coordinates repointed). ADR48
1f3cf73ff, ADR18 ea66812b5 (FIFO contradiction flagged for owner ruling).
Advisory tuning b5fd2193b: interval + restricted prefix + clause-scope,
accusations 12 to 4, promotion not earned. Plans census 41ea8d380.
**Hashless correction (append-only):** part 10 lines 202/240/323/619/728/
793/817/840/925/1077/1124/1153/1225/1426/1456/1508/1540/1717/1743/1755/
1791/1845/1871/1946/1971 = 2254aa5fb f8d586e98 1fea3e8cc 031edbb6f
932ecdc39 77b903352 db7baf3ee 39ce0e182 f7fd2b706 9f728dda5 d0526265a
(9f728dda5+d0526265a+af0d5fc46) 6086d7649 1205655e3 49a022ff4 65bdd83ef
e04fade5c 3b140261f e4f464788 f97a2a3e4 d93580234 e3cd4cfd5 631c6bc38
6ea6abf87 6668c3427. Part 11 lines 247/375/491/522/554/598/640/687/709/
741/966/988/1009/1030/1250/1404/1513/1853 = 0d3493574 0fc3e4164
f1f8e2847 b41388075 ff3148721 df3e9963d a0f5a63a5 b7dd5c975 e7a05564a
f810f176e 3c5620b88 df8c09a2d e2daa6cfc 2dd3e3917 0a6c471f6 b94c59ea3
a23569562 be13cb255. Part 12 rotation entry = df9aa8bbb.
**Commits:** 5716ef4df, 1f3cf73ff, ea66812b5, b5fd2193b, 41ea8d380.
Nothing pushed from this lane.

## 2026-12-25 — kasirmu-hal coverage batch: 81.85 to 90.22, clears 85

**Ranking update:** The standing coverage ranking around this lane,
with the hal result from this entry folded in, is:

| Crate / group | Coverage | Target | Gap | Notes |
| --- | ---: | ---: | ---: | --- |
| platform-core | 82.39% | 85 | 2.61 | below target; next named candidate |
| kasirmu-hal | 90.22% (3193/3539) | 85 | above by 5.22 | this lane; baseline 81.85% |
| platform-kernel | above target | 85 | — | already over target |
| kasirmu-local-api | above target | 85 | — | already over target |
| kasirmu-media | exactly 80% | 80 | 0.00 | at target, no margin |
| modules-* | above target | 80 | — | already over target |

**Problem / why hal:** At baseline kasirmu-hal measured 2544/3108 =
81.85% against the 85 platform-API target (gap 3.15 points, 564
uncovered lines, 98 covered lines short at the baseline denominator),
while platform-kernel and kasirmu-local-api were already above 85 and
the modules group was above its 80 target. Hal was chosen because a
large share of its uncovered lines sat in reachable pure logic —
loopback/EDC codec and authorisation, TCP/serial transport bounds,
scanner/HID decoding, ESC/POS, receipt and KDS-chit rendering — where
fail-closed fixes plus pins could move the number, rather than only in
hardware-bound paths. platform-core at 82.39% (gap 2.61) is the
remaining named below-target crate in the table above.
**Solution:** Eighteen hal commits landed on 2026-12-25, grouped by
slice. Loopback/EDC: `4a9f7655a` codec decode fails closed on
malformed frames, `f9d90bfd3` codec encode refuses injectable or
oversize fields, `bd17d1b9c` authorize never fabricates a capturable
id, `75ebd62b8` unknown loopback address fails closed offline,
`09fb67564` resilient EDC stale completions and zero config.
Transport/scanner: `a053fb0cd` TCP printer retry reports the first
failure, `8a611dac0` TCP address normalisation and resume bounds,
`1594fb404` serial write join failures report Io and drop the port,
`6c9aa065f` serial display drops dead port and sanitizes lines,
`3cd1d4d70` empty scanner frames rejected and multi-key HID decoded,
`bc5e21900` dead first-key HID helper dropped. Identity/types:
`5749a3de4` fake-port write-path pins for the serial printer,
`f44e89636` drawer pin table and refusal kinds, `f3c02f24f`
HalError kind/clone table and empty identity types, `312fa6c04`
bootstrap and discovery device identity normalised. Receipt/render:
`f68f5e522` ESC/POS text filtering and empty/oversize QR/barcode,
`9c82369a9` grouped no-decimal money and blank receipt fields,
`67455f5a9` KDS chit sanitises text and omits blank fields. Across
the range the crate changed 35 files (+5221/-429; production sources
+1320/-384), the rest being sibling tests.
**Verification:** Final check at HEAD `67455f5a9`, serialised under
the sync-lane lock, hal paths clean (unrelated in-flight files in the
license-server, foundation, superseded-docs and journal paths left
undisturbed). Full suite `cargo nextest run -p kasirmu-hal
--all-features`: 643 passed / 0 failed / 0 skipped. Canonical
measurement twice (`cargo llvm-cov clean --profraw-only` before each
run, then `cargo llvm-cov -p kasirmu-hal --all-features --json
--summary-only` to /tmp, dev profile with CARGO_PROFILE unset): both
runs read lines 3193/3539 = 90.22%, regions 4791/5427 = 88.28%,
functions 496/556 = 89.21%, with identical denominators and identical
per-file covered/total pairs; each llvm-cov run also executed the
643-test suite green. Phantom sanity clean, so no full-clean
remeasure was needed: the 3539 denominator sits against 9169 lines
across the 34 measured production files, no per-file denominator
exceeds its file size, and denominator growth from the 3108 baseline
(+431) is explained by the production additions above while covered
lines rose 2544 to 3193 (+649) and uncovered lines fell 564 to 346.
Against the 85 target the crate now clears by 5.22 points (184 covered
lines above the 3009 needed at the current denominator). No floor was
edited in this lane and nothing was pushed; this journal append is
left uncommitted for the multi-lane batch.
**Test counts:** 643 passed / 0 skipped (nextest, all-features), plus
643/643 inside each of the two canonical llvm-cov runs. Remaining
uncovered lines by file, descending: transport/usb.rs 74 (168/242),
drivers/usb_printer.rs 55 (75/130), registry.rs 45 (293/338),
drivers/usb_scanner.rs 32 (108/140), drivers/receipt.rs 24 (643/667),
transport/serial.rs 22 (54/76); every other measured file is at 17 or
fewer uncovered, and 17 files are at 100%.
**Remaining risks / follow-ups:** platform-core (82.39%, gap 2.61) is
the next named crate below its 85 target. kasirmu-media sits exactly
at 80 with no margin, so any denominator growth there drops it below
target. The hal remainder concentrates in USB transport/printer/
scanner paths that need real or faked hardware seams to reach further;
the crate is comfortably above target, so that is optional hardening,
not a target risk. A floor ratchet for hal, if wanted, is a separate
decision from this measurement and was not taken here.

### Website 10-hour plan (2026-12-25 evening)

- Perf raster/SVGO/image budget, refunds + multi-branch guide pairs (20), devices retry, parity, schema OS truth, WebKit 11, CSP promotion staged behind flag.
- Deep audit majors fixed: privileged worker admin authorization, legacy cookie expiry, CSP-report cap, frame protection, gate population floors, honest EDC/KDS/multi-store claims.
- Verified check 0, 1,914 unit, e2e 131/131, sitemap 132. Release flip and linux baselines gated on publish/push. Nothing pushed by website lane.

## 2026-12-25 — PR #156 repair round 1 (PR manager lane)
Opened early for CI signal at 61 commits. Reds: clippy lan lifetime
(+17 masked err_expect in noise tests), citation-drift reports cite
past EOF after specta shrink, website sizes (worker.ts + its test),
latent linux download visual baselines stale after wordmark fix.
Repairs landed patch-apply + pathspec (staged 7 throughout): lifetime
elided, cite :330->:218, worker responses deduped under ratchet
(66157->63404 B, test split 86->86), linux download-1280 pair
regenerated via workflow and eyeballed. No baseline weakened.
Pushed for verdict.

## 2026-12-25 — PR #156 repair round 2 (PR manager lane)
Round 1 verdict 23 pass / 3 fail (website+visual green, aggregator
artifact). Reds: clippy needless_range_loop x2 in hal resilient tests,
comment-citations 2 blank-line cites. Repairs landed patch-apply +
pathspec (staged 7): enumerate OP_NAMES, cites ctx :607->:612
(lock_global) and edc :141/:128->:137/:123. Workspace clippy as CI
pre-cleared exit 0; comment-citations/citation-drift/cite-lines exit 0,
unresolvable 115 unchanged. Pushed; loop until full green.

### Website security plan (2026-12-25 night)

- Dev prototypes stripped, session scoped, proxy allowlist/Origin gate, CSRF exchange/logout, durable CSP marker, verify-deploy matrix, axe quadrants, CI self-tests, parser fixes, audit round 2 traversal/redirect/claims.
- Verified 1,929 unit, e2e 141/141. Release flip gated publish; linux pricing baselines post-push. Nothing pushed by website lane.

## 2026-12-25 — Doc Auditor 12h revised plan sweep

**Problem:** gate-roster red on unrostered CSP dist gate; specta registry
docs stale at 42/41; pause/jeda retrieval zero-hit; register census
lagging closures; cli-package-dev workflow undocumented.
**Solution:** website-csp-dist-live rostered and gate-runners checker
extended to resolve named workflows; specta truth 93/92 with deferred
s48; must-index curated terms + vN tokens (Red-first, 8/8); LAN PSK
closed, unmarked H2 ratchet 5->1, census 14/17/1; seven live workflows
inventoried. FIFO refund brief and legal retention/refund briefs
prepared for owner ruling, not relabelled.
**Commits:** fb17e91eb, d7b2f9831. Pathspec-only, nothing pushed.

## 2026-12-25 — FIFO ratified, legal templates, specta acceptance, stale cohort, advisory ancestor

**Problem:** FIFO contradiction awaiting ruling; legal template refund/retention
contradictions and Xendit naming; specta criterion-7 unrecorded; stale cohort;
advisory ambiguous bucket.
**Solution:** Split credit rule ratified and relabelled correction-forward
(ADR-18/19/20, status, CHANGELOG), code/tests verified incl completing-refund
and void nuances. Hybrid refund + retention split-by-data-class templates,
UU KUP obligor RESERVED for counsel, Xendit removed. Specta criterion-7
acceptance recorded 115/113 all legs green, 22 shell-size lines attributed.
Stale next-30 re-audit addenda. Advisory ancestor-unique: ambiguous 29 to 17,
12 resolved, ADV-OOR? tier, self-tests green; DEPLOY pin repointed, two
advisory accusations verified exact and left.
**Commits:** 62f0d63e4 pathspec-only, nothing pushed. Scoreboard: docs index
1027 current, records 715/74 ADRs, cites 444/444, register-hygiene OK.

## 2026-12-25 — platform-core + kasirmu-media coverage batch (final lane)

**Problem:** platform-core sat at 2686/3260 lines (82.39%, 503 tests)
against an 85 target; kasirmu-media at 360/450 (80.00%, 32 tests)
against an 80 target. Several refusal and boundary surfaces were
unpinned, and a few latent bugs hid in the unpinned paths.
**Solution:** Six slices. PC1 raw-settings origin-stamp LWW pins plus
a stamped-terminal-id trim fix; PC2 typed-settings refusal/default
pins; PC3 statement/proof exact-shape skip and bare end/begin split
fixes; PC4 manager/terminal/RBAC pins plus rejecting a non-object
terminal profile; M1 media storage-stub, format and metrics-counter
pins; M2 compress/crop/pipeline/thumbnail boundary pins plus
crop/thumbnail fixes. Canonical coverage was measured twice per
crate (dev profile, profraw-only clean before each run). The first
platform-core pair read a phantom denominator (4380 lines, with
proofs.rs at 1070 counted lines against 894 file lines and
statements.rs 373 against 365), so a full `cargo llvm-cov clean
--workspace` ran in a quiet window (3682 files, 1.1 GiB removed) and
both crates were remeasured twice. Post-clean runs were identical
with no file denominator above its file line count: platform-core
3062/3336 lines (91.79%), regions 4561/5212 (87.51%); kasirmu-media
444/451 lines (98.45%), regions 625/639 (97.81%). Lowest
platform-core files: pool.rs 15/21 (71.43%), starter_location.rs
61/78 (78.21%), settings/typed.rs 407/512 (79.49%). Coverage floors
were not edited; nothing was pushed.
**Commits:** e59b9c60d, 5eb7dae73, c0908fb96, 06b03dac5 (platform-core);
df75260aa, af7d18ff1 (kasirmu-media). All verified as ancestors of
HEAD c0908fb96 at final measurement; lane paths clean, other lanes'
working-tree changes left untouched.
**Test counts:** `cargo nextest run --all-features` green in full:
platform-core 568/568 (baseline 503), kasirmu-media 88/88
(baseline 32), 0 skipped in both.
**Remaining risks:** Pinned-but-unfixed hazards for the owning lanes:
`pg_sync.require_tls` garbage values fail open instead of refusing;
negative credit/margin values are not clamped; media storage is
still a PLANNED stub (refusals pinned, no real object storage); WebP
input passes through untransformed. Separately, a wtree-guard
incident during this batch reverted three non-lane files (core
migrations_tests, pilot onboarding, an archived audit record); the
owning lanes should verify and restore those changes if still
wanted. Raising the platform-core/media coverage floors to match
the new measured levels is a follow-up decision, not done here.

## 2026-12-26 — Doc Auditor revised 12h plan (H1-H12)

**Problem:** Release docs copied ADR-79 target pilot shape as published
state; v0.0.43 publishes only an unsigned macOS arm64 DMG. Agents-mirrors
red on six-vs-seven workflows. Coverage comments stale, register ratchet
owed, freeze successor unbriefed.
**Solution:** Release truth trued across README both locales, onboarding,
admin guide, ARCHITECTURE, upgrade, ci-pipeline. Coverage board comments
trued, phantom pointer added. Register tokens evidence-only, ratchet
H2 1->0 H3 38->22. Freeze-successor brief appended to freeze plan
(recommend successor declaration, ruling owed before 2026-12-31).
MUST_INDEX refund+bindings. Specta POS/mobile auth conditional: not
landed at prep, fallback stale cohort applied.
**Commits:** 5149ea6d6 pathspec-only, nothing pushed. Journal batched.

## 2026-12-26 — Notification handlers: injectable limiter, dedupe claim released on spawn drop

**Problem:** `handlers.rs` kept the concurrency semaphore (16) and spawn-queue counter (cap 64) in process-global statics. Under plain `cargo test` / llvm-cov (one process, parallel threads) the queue-filling and permit-holding tests dropped or starved unrelated handler sends in the same binary — 6 failures, green only under nextest's process-per-test. Production wart in the same path: handlers claimed the dedupe fingerprint before spawning and never released it when the spawn was dropped (queue full or no Tokio runtime on the publisher thread), suppressing redelivery for the whole 600 s window.

**Solution:** Semaphore + queue counter moved into a `NotificationLimiter`. Production handlers share the one global limiter via `::new` (pinned by `production_handlers_share_one_global_limiter`); tests inject a fresh limiter per handler via `with_limiter`, so no `#[serial]` key was needed (`serial_test` was already a dev-dependency but stays unused here). `spawn_notification` returns whether the task was accepted; all three handlers release the dedupe claim on a drop. Poison tests are now deterministic: queue test asserts exactly 64 accepted / 10 dropped from the synchronous return value, backoff test polls the shared attempt counter instead of sleeping. New pins: queue-full and no-runtime drop release for all three handlers, `accepted == false` release for all three, dedupe expiry at the window boundary (`claim_at` seam), capacity FIFO eviction, key differentiation by content, backoff cap under paused time, closed-semaphore refusal.

**Commits:** `3b3c6760a` fix(notification): release dedupe claim when spawn drops send (handlers.rs + handlers_tests.rs only, pathspec; not pushed).

**Test counts:** Red first: queue-full redelivery asserted 1 sent, got 0 (nextest, 3 tries). Green: 29 handler tests (was 20) pass under plain `cargo test -p kasirmu-notification handlers` 10/10 repeat runs under the lane lock, plus `test-tdd.sh --test queue_full_drop_releases` and rustfmt check. Full crate was 83 passed before a concurrent lane's email-scheduler test additions landed in the same crate. Mutations all killed: no claim-release on drop, overflow reporting accepted, no release on not-accepted, backoff cap removed, dedupe expiry `<=` boundary, and tests re-sharing the global limiter (multiple handler failures in each of 3 plain runs).

**Remaining risks / follow-ups:** Notification coverage toward the 80 target still needs a canonical re-measure now that the handler suite is green under plain cargo/llvm-cov; that measurement was not run in this lane. The global limiter caps remain process-wide by design — a burst in one handler can still drop another handler's send, now with redelivery able to retry instead of being suppressed.

## 2026-12-26 — Stewardship sweep: all gates green at 3b3c6760a

Archive-graded scoreboard: docs index current 1027, records OK 715/74 ADRs, adr-status 0, cite-lines 444/444 0 drifted (advisory strong 1/gone 1 residue false pins), audit-stamps OK, ci-docs-drift 0, agents-mirrors OK, docs-budget OK, gate-runners 153/153, plan-citations clean (denominator 0), register-hygiene OK 14/17/0, selftests wired OK. Name sweep 0 in repo .md. Journal part 12 under cap, no rotation. No doc edits owed: landings since last round were website macOS claims and a notification fix; mobile-auth/specta live docs carry no stale claim found. Nothing committed, nothing pushed.

## 2026-12-26 — WhatsApp matrix: impossible Retry-After dates, error-code preservation

**Problem:** `whatsapp.rs` sat near half coverage with the Retry-After
parser, 429 defaults, error-shape handling, `from_env` success, and
the exact wire shape unpinned. Two real defects hid in the gaps:
`parse_retry_after` validated only `day <= 31`, so "31 Feb" rolled
over into March in the civil-date conversion (Red: `Some(983577600)`,
i.e. 03 Mar 2001; a 2098 variant produced a 2.25-billion-second
retry), and `handle_send_response` dropped the Meta error code when
the body carried a code but no message, while an empty message
defeated the 429 "rate limited" default.

**Solution:** Impossible calendar dates (per-month lengths, leap-year
aware) are malformed and fall back to the caller's 60s default. The
weekday name is deliberately not cross-checked against the date — it
is redundant with the authoritative calendar fields, and rejecting a
precise retry time over it would swap it for the 60s default; pinned
by an explicit test. Error handling now filters empty messages and
preserves a code-only diagnostic. Added 18 table-driven tests:
delta-seconds, all twelve months at exact epochs, time/past/leap
edges, malformed HTTP-dates, rejected and unusable-id
`parse_response` shapes, 429 defaults (missing/malformed/impossible
header, missing message, non-JSON body), 429 winning over the
template code, template code on a text send, all error
message/code combinations, closed-port `Network` errors on both
send paths, config refusal table, `from_env` success with trimming
and secret wiring (serial), missing-token/blank-secret, and exact
wire shape (empty params + default `id` language, text+currency
params + `en_US`, text body) including the bearer auth header —
loopback stub only, no real credentials or network.

**Commits:** `09b868d2f` fix(notification): reject impossible
Retry-After dates, keep error code (whatsapp.rs + whatsapp_tests.rs
only, pathspec; not pushed). Journal append uncommitted.

**Test counts:** Red first: 4 failures (impossible-date rollover,
code dropped, 429 impossible-date default, plus one assertion bug in
the new debug test, fixed). Green: 47/47 whatsapp tests, 134/134
full `kasirmu-notification` crate, rustfmt check clean. Coverage
(`cargo llvm-cov -p kasirmu-notification`): whatsapp.rs 97.58%
lines / 95.09% regions, crate TOTAL 96.66% lines. Eight mutations
all killed: calendar check removed, month arm swapped, 429 default
30, accepted comparison inverted, currency amount zeroed, default
language `en`, preview_url true, code-only arm dropped. Clippy
`-D warnings` on the crate fails only on a pre-existing
`bool_assert_comparison` in `lib_tests.rs` (another lane's file, not
touched); no warnings in the whatsapp files.

**Remaining risks / follow-ups:** The literal `message_status`
value remains unverified against a real Meta body (documented on
`parse_response`); non-"accepted" values are now pinned as rejected
with the id preserved. `with_app_secret` keeps a padded secret
verbatim while `from_env` trims — pinned as-is so a future trim is a
deliberate change. Raising the notification coverage floor toward
the measured level is a follow-up decision, not done here.

## 2026-12-26 — Notification lib/mock coverage pins (currency fallback, error Display, mock failures)

**Problem:** In `kasirmu-notification`, several behavior trades had no discriminating test: `TemplateParameter::currency` with an unparseable code falling back to the USD exponent (while retaining the original code), the exact `Display` prefixes of the Api/Network/InvalidPhoneNumber/TemplateNotFound/InvalidRequest variants, a non-hex 64-char webhook signature, and the mock's `MockFailure::Config`, `Default`, live `set_fail_message` update, and validation-before-configured-failure ordering. The exponent-1 factor arm in `currency` also looked like a gap.

**Solution:** Test-only pins in `lib_tests.rs` and `mock_tests.rs` (8 new tests, no production change). Exact-string Display assertions; the Network pin builds a deterministic `reqwest::Error` from an invalid header value, so no network is involved; the currency pin uses wrong-length and non-letter codes whose USD-exponent values discriminate against IDR/KWD-exponent fallbacks; the mock pins cover Config on both send paths, Default-as-new, live Api message update without converting a RateLimited failure (stored message still updates for the next arming), and validation winning over an armed failure on both paths. The exponent-1 arm is unreachable — the foundation exponent table only yields 0/2/3 for any constructible `Currency` — so it is documented in the test comment rather than padded over.

**Commits:** `10b0c2018` test(notification): pin error display and mock failure paths (pathspec commit, 2 files, +199; not pushed).

**Test counts:** `CARGO_PROFILE=tdd cargo test -p kasirmu-notification --lib` — 134 passed, 0 failed. `rustfmt --check --edition 2024` clean on both files; pre-commit hook green including its cargo-check step. (`scripts/tests/test-tdd.sh` without a filter dies on an unbound `FILTER_ARGS[@]` under the system bash, and bare `cargo` needs `/opt/homebrew/bin` on PATH for sccache — both worked around, neither fixed here.)

**Remaining risks / follow-ups:** The exponent-1 arm stays defensive dead code unless the foundation table grows a 1-exponent currency; if it does, this lane's currency pin needs the new code added. Journal entry left uncommitted per lane protocol.

## 2026-12-26 — Email scheduler SMTP delivery pinned end to end

**Problem:** `send_email_via_smtp` was untouched by tests and the
`try_send_scheduled` happy path never ran end to end; existing tests
stopped at pre-SMTP gates or drove `deliver_recipients` with a
closure. The should-send=false, empty-recipients, prune, ledger and
report-load error paths were likewise unpinned.
**Solution:** A loopback plain-SMTP stub in the sibling tests
(127.0.0.1, ephemeral port, unauthenticated — the one plaintext shape
the shared transport builder permits; captures recorded before the
stub replies, so no sleeps or races) drives the real lettre transport
through happy-path ledger+timestamp close-out with stale-row pruning
and re-poll dedup, mid-list RCPT rejection with remainder-only
re-poll, timestamp-record failure (trigger-blocked settings insert)
recovering without re-send, prune failure (trigger-blocked delete)
not blocking the send, and selective DB failures (a settings view
whose value projection overflows for chosen keys) proving ledger and
schedule-check errors propagate instead of being guessed. Disabled,
not-due, empty-recipient, invalid-recipient and corrupt-schedule
gates, invalid-from and credentialed-plaintext refusals, record
failure aborting before the next recipient, unreachable-server and
newline-subject encoding are pinned directly. `poll_once` was
extracted from the scheduler loop so its error-swallowing is testable
without spawning the infinite loop; behaviour is otherwise unchanged.
Two findings recorded, not fixed: lettre RFC 2047-encodes a
newline-bearing subject (no header injection, pinned), and an invalid
TLS relay host is not refused at transport build — it fails later at
DNS/connect, so no deterministic build-refusal pin exists there; the
credentialed-plaintext refusal is the build-time pin. Eight mutations
(inverted should-send, removed empty-recipient check, prune error
propagating, ledger error swallowed, record failure ignored,
invalid-from fallback, final timestamp skipped, poll_once unwrap)
were each confirmed to fail the new pins, with the production file
restored byte-identical after each.
**Commits:** c6f2a3e1f (not pushed).
**Test counts:** email_scheduler 10 to 33 tests; full
kasirmu-notification crate 134/134 at final verify (parallel lanes
were landing slices in the same crate concurrently). Measured with
cargo llvm-cov after a profraw-only clean: email_scheduler.rs
197/205 lines (96.10%), crate total 985/1019 lines (96.66%, including
the parallel lanes' work; the lane-start baseline handed over was
516/1014). Remaining missed lines are the run_scheduler_loop shell
and the message-build error arm, unreachable with validated
mailboxes. Clippy was clean over the lane files; a later crate-wide
clippy run was blocked by an in-flight bool_assert_comparison in
another lane's lib_tests.rs, left untouched.
**Remaining risks:** Due-schedule tests set send_at_time to the
current UTC minute (the pre-existing pattern), so a stall over the
two-minute window or a midnight period rollover mid-test could flake;
the stub's accept threads are detached for the test process lifetime.

## 2026-12-26 — kasirmu-notification final verification (child lane)

**Problem:** The four notification slices (handlers 3b3c6760a, whatsapp
09b868d2f, lib/mock 10b0c2018, email c6f2a3e1f) needed an independent
final verification: full-suite stability under shared-process repetition
and a canonical coverage measurement repeated twice to rule out phantom
denominators.
**Solution:** Verification only, no code edits. Crate working tree clean
before and after; HEAD moved under parallel lanes during the run
(c6f2a3e1f at first probe, 7b5dc800c at run start, 2dbd17512 at run
end) with all four landed commits ancestors of HEAD throughout.
Nextest once: 134 tests run, 134 passed, 0 skipped. Plain
`cargo test -p kasirmu-notification` repeated 5x in the shared
process: 134 passed / 0 failed every run (plus 3 ignored doc-tests),
no flakes. Canonical coverage measured twice sequentially in the dev
profile (`cargo llvm-cov clean --profraw-only` before each, then
`cargo llvm-cov -p kasirmu-notification --all-features --json
--summary-only`): both runs identical — lines 985/1019 (96.66%),
regions 1417/1477 (95.94%), functions 120/128 (93.75%), matching the
preliminary 985/1019 exactly. Per file (lines, regions):
email_scheduler.rs 197/205, 322/339; handlers.rs 329/343, 432/448;
lib.rs 145/151, 160/166; mock.rs 72/72, 96/96; whatsapp.rs 242/248,
407/428. Phantom sanity: every per-file denominator is well under the
file's on-disk line count and the denominators sum to the 1019 total,
so no phantom inflation and no full clean was needed.
**Commits:** none (verification only; this entry left uncommitted).
**Test counts:** 134/134 nextest; 134/134 x5 plain; coverage as above.
**Remaining risks:** None new; the email lane's recorded due-schedule
timing caveat stands, but five shared-process repetitions and two
coverage runs showed no instability.

## 2026-12-26 — kasirmu-lua past 85: global-hook leak into plugin envs fixed

**Problem:** kasirmu-lua measured 416/497 = 83.70% (target 85). Uncovered clusters were the per-env pricing doors. Pinning them exposed a real isolation leak: `apply_discount_in_env` / `calc_line_tax_in_env` / `validate_order_in_env` used `env.get`, which follows the `__index` chain to shared globals — a global legacy hook fired for every plugin lacking its own (validate errors would duplicate per plugin). Also `validate_order` entries were read as typed String, coercing `42` to `"42"` instead of failing closed.

**Solution:** raw lookup on all three in-env doors; strict string-entry match in `parse_validation_errors`; pins for per-env pricing (valid/mistyped/raising/non-function), `load_file_in_env`, `Default`, `load_dir` on a file, bridge partial-failure and empty-owner guards. Red first on the leak and the coercion.

**Commits:** `09c234ae8`, `7b5dc800c` (pathspec, nothing pushed).

**Test counts:** 97 → 107 passed. Coverage: first final read was phantom (lib.rs denominator 387 → 613, 65.28%); after full `cargo llvm-cov clean` in a quiet window, twice identical **472/507 = 93.10% lines, 87.28% regions** at `7b5dc800c`. Denominator stable post-clean; proposed floor for the floors owner: 91.1 (measured − 2), lua currently unfloored.

**Remaining risks / follow-ups:** init error paths in `LuaRuntime::new` remain uncovered (VM-init failures not injectable); bridge registry-retrieval failure arm likewise.

## 2026-12-26 — qris-core coverage past 90 target
**Problem:** qris-core measured 1454/1734 = 83.85% lines (79.41% regions) against the 90 critical target, phantom-checked per-file denominators against file sizes.
**Solution:** Meaningful pins only: decode/render round-trip to exact payload plus refusal paths and logo/oversized render (f7d761aad, mutation-proven by truncating decoded content); validate-all exhaustive collection, empty optional fields, tip wire formats, every builder setter round-tripping through parse, provider GUID naming and additional-data emptiness (2dbd17512, mutation-proven on provider name). Suite 99 -> 113 passed.
**Commits:** f7d761aad, 2dbd17512 pathspec-only, nothing pushed. Final canonical measurement twice identical: 1614/1734 = 93.08% lines, 2373/2691 = 88.18% regions. Floor untouched; ratchet proposal: measured-2 = 91.0 on this denominator, for the floor-owning lane. Remaining uncovered clusters: payload.rs accessor/conversion arms, notification refusal arms, tlv/crc error arms.

## 2026-12-26 — kasirmu-security macOS keychain seam: fake-backed tests

**Problem:** Two of the three macOS keychain tests could not run over SSH: with no GUI session the login keychain cannot prompt to unlock, so `set_generic_password` fails with errSecInteractionNotAllowed ("User interaction is not allowed") — reproduced: `macos_roundtrip` and `macos_overwrite_existing` fail, `macos_delete_nonexistent_returns_false` passes. The module's mapping logic (absence vs genuine failure, UTF-8 refusal, error propagation) was therefore unmeasurable in that environment, and the tests touched the real keychain by design.

**Solution:** Injectable backend seam: the raw generic-password calls moved behind a `GenericPasswordBackend` trait object held by `MacOsKeychain`; the production default (`SecurityFrameworkBackend`) forwards to the Security framework with the same `OZ-POS` service name and the same error strings, and the injection constructor is `#[cfg(test)]`-only. Nine fake-backed tests pin the roundtrip/overwrite/delete-nonexistent assertions plus refusal paths (genuine failures -25308/-12800/-25293 are not absence on get or delete, a failed write stores nothing, non-UTF-8 bytes are refused, default `rotate_key` staging archives and cleans up, production default is durable without touching the keychain). The three real-keychain tests keep their assertions verbatim and are now `#[ignore]`d with the GUI-session reason, mirroring the Linux backend's D-Bus-bound tests. Mutation-proven: downgrading any get error to absence, any delete error to already-gone, drifting the service name, and lossy UTF-8 decoding each fail their pin; file restored after each mutant.

**Commits:** `dc9c4e79e` (pathspec, two files, nothing pushed).

**Test counts:** scoped `--test macos` 9 passed; full crate 122 passed, 3 skipped (the ignored real-keychain tests); clippy `--all-targets -D warnings` clean. No coverage measurement run in this lane (coordinator measures).

**Remaining risks / follow-ups:** The three thin `SecurityFrameworkBackend` forwarding methods remain environment-bound and uncovered by the fake; verify them by running the ignored tests explicitly in a GUI session with an unlocked keychain. Windows/Linux backends were not touched.

## 2026-12-26 — kasirmu-payment past the 90 critical target

**Problem:** Canonical per-crate measurement read 1338/1520 = 88.03% lines
(regions 86.24) against the 90 critical target, HEAD 3b3c6760a, phantom
sanity clean (per-file denominators plausible against file sizes).

**Solution:** Five mutation-proven slices over the uncovered clusters, no
padding: full TenderState string/transition matrix; blank-but-set gateway
env keys now refuse at construction on every from-env door (Stripe, QRIS,
Paddle) via one shared guard, with the Paddle stub pinned fail-closed on
every operation; fallback-chain Deferred stop, empty/exhausted chain, and
per-tenant breaker sharing; QRIS duplicate-sale and capture-poll terminal
states (deny/failure/expire with and without gateway messages, unknown and
other-order duplicates staying duplicates, malformed refund/cancel bodies);
Stripe/Square error-classification arms, malformed refund bodies, and
header-illegal key construction.

**Commits:** cacceec39, e105f6c89, 62fe6c4eb, 6f8d402f3, cea362be1
(pathspec, nothing pushed).

**Test counts:** 344 -> 361 passed / 0 skipped (full crate, all-features).
Final canonical measurement twice identical at HEAD dc9c4e79e:
1444/1526 = 94.63% lines, regions 93.77. Denominator grew 1520 -> 1526
from the new env-key guard; covered lines +106.

**Remaining risks / follow-ups:** Floor untouched per lane boundary —
proposed ratchet for the team-leader lane: 94.63 measured minus 2 = 92.6
on this denominator, replacing the phantom-era 57.9. Paddle remains a
planned stub (75.9% of its small surface covered); constructor placeholder
credential for header-illegal keys is pinned as no-panic, gateway refusal
is the backstop.

## 2026-12-26 — Stewardship-weighted 12h doc audit round

**Problem:** Specta counts stale (93/92 vs 115/113), stale cohort and
register ratchet owed, must-index stem collision flooding bindings,
freeze-successor brief incomplete for ruling.
**Solution:** 16 stale audit records re-audited (onsubmit class-closed
withdrawn, 24 sites); register H3 unmarked 22 to 8, census 12/19/0
and 4/20/8; freeze brief finalised; coverage floors decision brief
deferred section 50; exact-surface must-index plus dmg; advisory
hist phrases, strong accusations to 0.
**Commits:** 714adc127, cdef9812a, pathspec-only, nothing pushed.
Legal parity drift reported for website lane; name sweep zero.


## 2026-12-26 — kasirmu-api PG measurability: shared-DB fixture pollution, not a schema bug

**Problem:** At baseline the kasirmu-api suite (`--all-features`, disposable
Postgres on 127.0.0.1:15432) failed 2 PG cases as "unreachable" and silently
passed 3 more. Root cause, with evidence: the five remaining cases that
applied `PG_INIT` to the SHARED base database (`db_detail`,
`pg_exchange_rates_roundtrip`, and the three settings PG cases) died in
schema apply with `boolean = integer` (42883) at the tax_rates partial-index
DDL. The shared base DB held a drifted schema — `tax_rates.is_default` /
`is_inclusive`, `products.is_active` / `track_serial`, `users.is_active` as
BOOLEAN, `tax_rates` missing `is_active` — matching platform-sync's
`pg_integration` fixture DDL, which drops and recreates those tables with
BOOLEAN columns in whatever database it is pointed at. `PG_INIT` itself is
sound: it has never shipped BOOLEAN columns, and every throwaway-database
case applied it cleanly in the same run. The three silent passes were arms
that returned unconditionally instead of panicking under `pg-tests`.

**Solution:** Move all five cases onto `throwaway_test_pool` (the idiom the
rest of the suite and the cloud-server materialize tests already use;
settings reuses the pg harness via a test-only `pub(crate)` module), make
the silent arms panic under `pg-tests` like every other arm, and fix
`scripts/db/reset-dev-pg.sh`, whose `../crates` path resolved to the
nonexistent `scripts/crates` so the reset bailed after dropping the public
schema — now `../../crates`, resolved and checked before any drop. No
assertions weakened, no tests ignored; the skip-arm census still measures
111. The shared base DB was deliberately NOT reset: other lanes may hold
state there, and the api suite no longer depends on it.

**Commits:** `04ffaf4f2` fix(api): run remaining PG tests on throwaway
databases; `2286beff6` fix(scripts): point reset-dev-pg at the real PG_INIT
path. Nothing pushed.

**Test counts:** Baseline 436 passed / 2 failed / 5 skipped. After: scoped
5 converted cases 5/5; full crate `--all-features` 438 passed / 0 failed /
5 skipped (the ARCH-01 drain harness, ignored by design), run against the
still-polluted shared DB; `verify-pg-tests-ran.py --self-test` PASS
(census 111); `test-tdd.sh -p crates/kasirmu-api --test
precedence_scoped_only` PASS (the PG filter itself runs 0 tests without
the feature, by design).

**Remaining risks / follow-ups:** Cross-suite pollution is systemic, not
api-local: platform-sync's fixture will re-drift any shared database it is
pointed at, and any other suite still applying `PG_INIT` to the shared
base DB will fail the same way until it moves to a throwaway database or
the base DB is reset with the repaired script. `PG_INIT` has no
boolean-to-BIGINT type reconciliation for existing databases; no shipped
schema ever created those BOOLEAN columns, so this is a fixture-drift
hazard rather than a production migration bug, but a generator-level
reconciliation would close it permanently.

## 2026-12-26 — kasirmu-api + kasirmu-security canonical coverage measurement (both below target, neither floored)

**Problem:** Both crates were unfloored as unmeasurable on 2026-12-25
(api: PG failures; security: macOS keychain over SSH). The api PG
measurability fix (`04ffaf4f2`, `2286beff6`) and the security keychain
seam (`dc9c4e79e`) landed, so a canonical-protocol measurement was owed
before any floor or gap-closure work. Targets: api 85 (Platform/API),
security 90 (Critical).

**Solution:** Measurement only; no code or floor edits. Canonical
protocol per `scripts/coverage-floors.json` `_measurement_protocol`:
sequential under the shared cargo lock, `cargo llvm-cov clean
--profraw-only` before each run, dev profile (`CARGO_PROFILE` unset),
`cargo llvm-cov -p <crate> --all-features --json --summary-only`, plus
one full-JSON run per crate for the phantom check. Api ran against the
disposable Postgres container on 127.0.0.1:15432 via the
`OZ_TEST_PG_URL` default; the shared base DB was not reset or touched.
Crate trees were clean and identical throughout (state at `2286beff6`);
HEAD moved `70d91c700` -> `6fda6ecf3` -> `23a54190b` during the runs on
mobile/bridge/docs commits only, verified crate-tree-identical.

**Test counts / numbers:** kasirmu-api 438 passed / 0 failed / 5
ignored in every completed run; **5711/7311 = 78.12% lines, regions
76.55%** (7846/10249), functions 54.10%, 34 files — identical in four
runs (summary run2/run3/run4 + full JSON). First summary attempt failed
437/1/5: `pg_integration_rest_rls_non_owner` died in schema apply with
FATAL 57P01 "terminating connection due to administrator command" on
its throwaway database; the container never restarted (up 47h), and
the three reruns were green with identical denominators, so this reads
as a transient backend termination, not a suite defect — but it is a
second observed instance of shared-PG interference and worth watching.
kasirmu-security 122 passed / 0 failed / 3 ignored (real-keychain, by
design) in both runs; **414/468 = 88.46% lines, regions 85.67%**
(616/719), functions 72.73%, 7 files — identical twice plus full JSON.
Phantom check clean for both: every measured file exists inside its
crate, every per-file denominator is below the file's line count
(api ratios 0.24–0.94, security 0.06–0.37), no shim/deleted files; no
full `cargo llvm-cov clean` needed. Unmeasured on-disk files are test
files, module shims, and cfg-gated platform files (linux/windows).

**Remaining risks / follow-ups:** Both below target. Api needs +504
covered lines for 85 (1600 uncovered): largest clusters `pg/sales.rs`
270 uncovered (60.5%), `pg/products.rs` 168, `pg/tax_rates.rs` 139,
`routes/topology.rs` 132, `routes/memos.rs` 99 (24.4% — ack/list
handlers untested), `routes/products.rs` 85, `lib.rs` 77 (`serve`
untested); biggest zero-count functions include
`update_tax_rate_scoped`, `materialize_refund_tx`,
`list_missing_hashes`, `claim/release_sale_idempotency`. Security
needs +8 covered lines for 90 (54 uncovered): `macos.rs` 20 (real
`SecurityFrameworkBackend` get/set/delete, behind the 3 ignored
real-keychain tests), `test_helpers.rs` 15 (`CredentialGuard`),
`lib.rs` 11, `install_key.rs` 6, `tls.rs` 2. Floors untouched per
lane boundary — proposed first floors for the team-leader lane at
measured-minus-2: api 76.1, security 86.4, with the usual caveat that
CI grades a workspace run and feature unification can move
denominators. Gap-closure lanes should work the cluster map above;
security is within one small slice of target, api is a multi-slice
programme concentrated in the PG layer.

## 2026-12-26 — kasirmu-security gap-closure lane E: refusal branches pinned past the 90 target (estimated)

**Problem:** Canonical measurement put kasirmu-security at 414/468 =
88.46% lines against the 90 Critical target, needing +8 covered
lines. The uncovered clusters were `macos.rs` 20 (the real
Security-framework backend behind the ignored GUI-keychain tests),
`test_helpers.rs` 15 (`CredentialGuard`), `lib.rs` 11,
`install_key.rs` 6, and `tls.rs` 2. The first two are
environment-bound and padding respectively, so this lane worked only
the last three, and only where a refusal or error branch was
genuinely unpinned.

**Solution:** Sixteen test-only additions, no production change.
`lib_tests.rs`: the fail-closed `is_durable` trait default and the
`key_created_at` companion-entry delegation; staged-rotation success
(archive replacement, first rotation with nothing to archive),
cleanup failure not un-rotating, and early-write failures preserving
current and archive; all five poisoned-lock refusals in
`InMemoryKeyring`. `install_key_tests.rs`: a `FailingKeyring` stub
driving read-failure-is-not-absence, no unpersisted generated key
handed back, park/promote/retire failure states, malformed current
entry refusing begin and resume, first-key adoption parking nothing
(with the `<none>` Debug arm), the refusal Debug arm, and
existing-entry loading on a non-durable store. `tls_tests.rs`:
`load_key`/`load_ca` failing loudly by name when deleted after
validation, and a missing CA bundle failing validation. Every new
test was mutation-proven in two rounds (defaults flipped, cleanup
removed or made fatal, poison recovered via `into_inner`, write and
delete errors swallowed, durability checked before loading, a
malformed key accepted as zero, the CA dropped from the validation
chain, read errors defaulted): each failed under its mutation and
passed after exact restore of the production files, which are
unchanged in the commit. No bug was found; the behaviour pinned was
already correct, which is why this is a coverage slice and not a fix.

**Commits:** `3f7737887` test(security): pin refusal branches in
keyring, install key, TLS (3 test files, +532 lines, pathspec commit
on the shared checkout; not pushed).

**Test counts:** Crate suite 122 -> 138 passed / 0 failed / 3
ignored (real-keychain, by design), plus 7 doctests, via
`cargo test -p kasirmu-security`; scoped nextest (tdd profile) 138
passed / 3 skipped immediately before committing; clippy
`--all-targets` clean; rustfmt check clean on the three files. Note
`scripts/tests/test-tdd.sh -p crates/kasirmu-security` with no
`--test` filter dies on macOS bash 3.2 (`FILTER_ARGS[@]: unbound
variable` for the empty array under `set -u`), so the scoped runs
used the equivalent `CARGO_PROFILE=tdd cargo nextest run
--manifest-path ...` directly. No coverage run in this lane, per
instructions, so the gain is an estimate from the cluster map:
about +11 covered lines (lib ~6 — the `is_durable` default and the
five poison closures; install_key 3 — adoption arm and both Debug
arms; tls 2 — the key/CA read-error arms), putting the crate near
425/468 = 90.8%, past the 90 target with a small margin. The
aim of +20 was not reachable meaningfully: the remaining uncovered
lines are the real macOS backend (20), `CredentialGuard` (15), and
OS-RNG failure closures, and covering any of those would mean a GUI
keychain, helper padding, or an RNG seam built only for coverage.

**Remaining risks:** The +11 is estimated, not measured — a
canonical coverage run should confirm the crate is past 90 before
any floor is set from it, and the margin over the threshold
(+8 needed) is only about 3 lines, so denominator movement from
feature unification in a workspace CI run could matter. The
poisoned-lock tests deliberately panic a spawned thread, which
prints a panic line into captured test output; harmless, but worth
knowing when reading logs. `test-tdd.sh`'s empty-filter failure on
bash 3.2 is unfixed and will bite the next lane that runs it without
a filter on this host.

### Website plan (2026-12-26)

- macOS download live, Windows honesty, identity/timeouts, guides 22 pairs, tier pins, gate residuals, audit round 3 fixes.
- Verified 1,951 unit, e2e 141/141. Linux baselines post-push. Nothing pushed by website lane.

## 2026-12-26 — kasirmu-api pg gap-closure lane B: two live PG bugs behind zero coverage

**Problem:** kasirmu-api measured 78.12% lines (target 85, +504 lines
needed), with `pg/products.rs` at 168 uncovered lines
(`list_missing_hashes` zero-count) and `pg/tax_rates.rs` at 139
(`update_tax_rate_scoped` zero-count). Writing behaviour tests for the
uncovered functions surfaced two live bugs the zero coverage was hiding.
(1) `scope_target_exists` interpolated the tax_rates column names
(`legal_entity_id` / `location_id`) into its probe of the target tables,
whose key column is `id` on both — every scoped tax-rate create/update
on Postgres failed with 42703 (undefined column) and answered 500,
while the SQLite twin probing `WHERE id` worked; the hub
scoped-authoring door was shut entirely. (2) `attach_product_images`
read `slot`/`position` as i32 while the port schema stores them BIGINT,
so deserialization failed on every row and any product WITH images
broke the PG get/list reads.

**Solution:** Red-first throwaway-database tests in the sibling test
files (`products_tests.rs`, `tax_rates_tests.rs`, new
`categories_tests.rs` / `settings_tests.rs`), then the two minimal
fixes: probe scope targets by `id` (the request-field names stay in
`unknown_scope_target`, where they belong), and read slot/position as
i64 with a checked narrowing to i32. Coverage added is behavioural:
missing-hashes tenant scope + refcount predicate, image attach order,
create conflict/FK/ledger/tenant scope, adjust-stock negative/overflow/
cross-tenant refusals leaving the ledger untouched, mapper field and
degradation arms, per-tier tax defaults, tier moves on update,
archived/cross-tenant/missing update refusals, category ordering,
settings upsert/scoped isolation/tx rollback/storage-failure. Six
mutations (refcount predicate, tier-clear predicate, is_active guard,
negative-stock guard, category ORDER BY, settings upsert) each killed
their test and were restored exactly.

**Commits:** three pathspec commits on the current branch (tax scope
probe, product image reads, categories/settings tests); journal left
uncommitted per lane protocol. Nothing pushed.

**Test counts:** 16 new tests (11 PG throwaway-database, 5 pure), all
green scoped; the 3 bug-exposing tests failed first with the exact
42703 / deserialize errors. Full `cargo test -p kasirmu-api
--all-features` under the lane lock: 490 passed / 2 failed / 5 ignored
on the first run — `pg_integration_rest_rls_non_owner` throwaway-open
transient (green on rerun, same shared-PG interference class as the
measurement entry) and a topology eligibility assertion in another
lane's in-flight files (green on rerun after that lane landed).
Estimated gain toward the +504: roughly +260–300 covered lines across
the four files; no coverage run taken, per lane boundary.

**Remaining risks:** error-arm lines (`.map_err` closures) in the row
mapper remain largely uncovered — they need schema drift to reach and
are not honestly testable against the real schema. The concurrent
default-claim Conflict arm in tax writes and the FK race arm are
likewise unreached. The RLS throwaway transient has now been seen
three times; worth a dedicated look if it recurs in CI.

## 2026-12-26 — Api gap-closure lane C: memo + topology route handlers

**Problem:** `routes/memos.rs` sat at 24.4% (99 uncovered; ack/list
handlers untested) and `routes/topology.rs` had 132 uncovered lines,
mostly refusal/error arms, in the api 78.12-vs-85 gap programme.
**Solution:** New `routes/memos_tests.rs` (admin-key and terminal-scope
refusals, ack identity, terminal mismatch, pg-unavailable arms, plus a
throwaway-PG handler roundtrip: sync → list with cadence → ack →
re-ack → delete-by-omission → broken-schema 500s) and topology
additions (diff create/update/archive/type-change, eligibility tier ×
location matrix + tenant-plan fallback, signing refusals, auth,
branch/invalid/blank-PIN publish refusals, supplied envelope, pull
watermark/limit clamp/empty-signature mapping, rollout-flag
vocabulary, eligibility/revisions-table read failures, malformed
previous diagram, insert-failure rollback). Six mutations killed
(list-mismatch inversion, diff double-count, eligibility cap, ack
blank-filter, admin-key bypass, pull clamp). The PG roundtrip was
Red-first on a real bug: `pg::ack_memo` filtered only memo+terminal,
so a terminal token minted under another tenant could ack this
tenant's recipient row wherever RLS does not bind the pool role;
all three ack statements now also filter `tenant_id` in code, like
the list path already did. Throwaway prefix is `oz_routes_memo` —
`oz_memo_routes` collided with the `oz_memo` stale-database sweep
and flaked the sync arm under parallel load.
**Commits:** this commit (pathspec: routes/memos.rs,
routes/memos_tests.rs, routes/topology_tests.rs, pg/memos.rs).
**Test counts:** scoped memos+topology 42 passed (incl. PG roundtrip
with `--features pg-tests` against 127.0.0.1:15432); full
kasirmu-api suite 516 passed / 1 failed / 5 ignored — the failure is
`pg_integration_rest_rls_non_owner`, the known shared-PG transient,
green in isolation.
**Remaining risks:** No coverage re-measurement in this lane (by
instruction); estimated gain is most of memos' 99 and roughly half to
two-thirds of topology's 132. Env-fallback arms of the rollout flags
and signing-key resolution stay untested (process-global env).


## 2026-12-26 — kasirmu-api gap closure lane D: PG router arms, serve startup, failure arms

**Problem:** kasirmu-api measured 78.12% (needs +504 covered lines for the 85 platform/API target). Lane D owned `routes/{products,settings,tax_rates,sales,images,exchange_rates,tokens,plans}` + `lib.rs`. The dominant uncovered shape was the Postgres arm of every dual-backend handler: only `pg::*` functions and the settings route were exercised on PG, never the router dispatch the cloud mount actually serves; `serve()` was wholly untested. A real inconsistency surfaced while reading `lib.rs`: the three `OZ_PRODUCTION` readers carried disagreeing literal sets — boot secret gate and image-dir default took `TRUE`/`ON` but not `yes`, HSTS took `yes` but not `TRUE`/`ON` — so `OZ_PRODUCTION=yes` served HSTS over the dev-secret fallback.

**Solution:** One `is_production_value` parser (union set, case-insensitive; widening only fails closed), pure `resolve_image_dir`, and `serve()` split into `build_serve_state`/`bind_and_serve` so startup refusals and a real-socket health round-trip are testable without env mutation. Two PG router round-trips on throwaway databases (master data; sales/tokens/images/settings) pin dispatch, tenant scoping, admin gating, idempotency replay and error mapping on the PG branch, via one shared `pg_router` helper (one new skip arm; census baseline 111 → 112). Image failure arms (storage 500 vs 400, batch framing caps/truncation, spine-lookup fail-closed pack), settings failure arms (phase-named 500s, malformed rows degrade per-field, tampered ciphertext fails closed), and dropped-table 500s across plans/exchange/products/sales/tax/tokens (never free/empty/null/404/401). Every slice mutation-checked.

**Commits:** `0d0a4283c` fix(api) production parser + serve seams; `5e3b476e1` test(api) PG router round-trips + census bump; `8d3b2eb60` test(api) image failure arms; `71aeff569` test(api) settings failure arms; `7b293bc6b` test(api) DB-failure 500s. Pathspec-only, nothing pushed. This journal entry is appended uncommitted: the file carries other lanes' uncommitted entries.

**Test counts:** 10 serve/production tests, 2 PG router round-trips (dozens of assertions each), 6 image, 3 settings, 6 DB-failure tests. Full `cargo test -p kasirmu-api --all-features` under the sync-lane lock: 521 passed / 2 failed / 5 ignored — both failures were `pg::*` tests killed by a Postgres connection termination (shared-cluster interference, the class already noted in this journal); both pass on rerun under the lock. No coverage run in this lane, per lane boundary.

**Remaining risks / follow-ups:** On a multi-tenant mount the read gate refuses every legacy-token write and every read-tier-token write outside the memo channel, so the master-data/sales/image write handlers' PG arms are unreachable there by policy (ADR-75) — the round-trips therefore mount `multi_tenant: false` and pin the handler branch, not that policy; whether image upload and master-data writes are *meant* to be cloud-unreachable deserves a ruling, since `require_admin_write` and the image-push scheduler both read as if they should work. `update_tax_rate` still has no registered route (exercised directly). Census self-test will stay red until the other gap-closure lanes bump the baseline for their own new skip arms (117 measured tree-wide with all lanes in flight, 112 committed here).


## 2026-12-26 — kasirmu-api gap closure lane A: pg/sales.rs idempotency, refund, validation arms

**Problem:** kasirmu-api measured 5711/7311 = 78.12% against the 85 platform/API target (+504 covered lines needed); `pg/sales.rs` was 414/684 with `materialize_refund_tx`, `claim_sale_idempotency`, `release_sale_idempotency` and `record_unguarded_sale` at zero count — the whole idempotency guard and the unwired ARCH-01 refund materializer had never executed in a test, and neither had most sale-validation refusals or the stored-status/currency read edges.

**Solution:** Fifteen tests in `pg/sales_tests.rs` only; `sales.rs` unchanged (no bug found — every pinned behaviour already held). Four pre-pool validation tests prove qty/line-amount/header-total/tendered refusals are `PgError::Validation` from an unreachable pool, so a refused payload never consumes a connection. Eleven throwaway-Postgres tests (shared `throwaway_test_pool` harness, disposable cluster at 127.0.0.1:15432, `pg-tests`-gated like `pg_tests.rs`) pin: claim → replay-original → cross-tenant independence → wrong-sale release is a no-op → holder release frees the key; concurrent claims have exactly one holder and the loser replays the winner; NULL-key unguarded records coexist and never block a keyed claim; refund header+lines materialize inside the caller's transaction with the caller's tenant stamped; refund-before-sale is the FK `PgError::Db` retry signal and writes nothing, then succeeds unchanged once the sale exists; all six refund validation refusals write nothing and leave the caller's transaction usable; a failing refund line leaves no header even on commit-of-aborted-tx; `materialize_sale_tx` rollback discards header+lines and a validation refusal inside the tx does not poison it; duplicate-id and line-FK failures are atomic; empty-lines sales round-trip; cross-tenant read/transition invisibility; Active → Voided with version bumps and refused transitions leaving version untouched. One schema/enum drift surfaced and is pinned as-is: the sales CHECK admits `'refunded'` (20260813_init.pg.sql:2643) but `SaleStatus` has no such variant, so `get_sale` serves it as Pending (with the warn) while `update_sale_status` refuses — the comment in `sales.rs` claiming no CHECK constraint on `sales.status` is stale for PG. Mutation proof in two batches (14 breaks: qty/amount/total/tendered guards, claim verdict inversion, release narrowing, NULL-key literal, refund currency/total guards, refund tenant stamp, tenant predicate, status fallback, version bump) — every targeted test failed, restored byte-clean, 15/15 green again. Note the tendered guard is double-covered by `validate_sale_charges`, so its mutation alone did not redden.

**Commits:** `b58a38e64` test(api): pin pg sales idempotency, refund, validation arms (pathspec: `crates/kasirmu-api/src/pg/sales_tests.rs` only, +865/-4). Nothing pushed. This journal entry is appended uncommitted, prefix-preserving: the file carries other lanes' uncommitted entries.

**Test counts:** scoped `test-tdd.sh -p crates/kasirmu-api --test sale_validation` 4/4; scoped nextest `--all-features` `pg_sales_` + `sale_validation_` 15/15; full kasirmu-api suite `--all-features` under the sync-lane lock 523 passed / 5 skipped / 0 failed. No coverage measurement in this lane, per lane boundary; estimated gain roughly +170–220 covered lines of the file's 270 uncovered (the four zero-count functions plus validation/read-edge arms), leaving mainly race-only arms.

**Remaining risks / follow-ups:** The claim "slot vanished mid-race" arm and the `update_sale_status` CAS lost-race re-read arm stay unpinned — both need a deterministic interleaving the current harness cannot force. The `'refunded'` status ambiguity (served as Pending) deserves a ruling: add a `SaleStatus::Refunded` variant or narrow the CHECK. Eleven new PG skip arms may need the census baseline bump other lanes have been carrying. The stale no-CHECK comment in `pg/sales.rs` `get_sale` should be corrected when that file is next owned.

## 2026-12-26 — kasirmu-api + kasirmu-security final verification: both targets met

**Problem:** kasirmu-api measured 5711/7311 = 78.12% against the 85
platform/API target and kasirmu-security 414/468 = 88.46% against the
90 critical target before gap lanes A–E landed; the pg skip-arm census
self-test was red (128 measured vs the 112 baseline pinned at
`5e3b476e1`), so neither crate had a closing measurement.

**Solution:** Census first, attributed per file at `5e3b476e1` (112),
HEAD (128) and the worktree (128): the whole +16 is committed api
test code — `pg/sales_tests.rs` 0 → 11 (`b58a38e64`) plus one arm
each in `pg/categories_tests.rs` and `pg/settings_tests.rs`
(`b91889159`), `pg/products_tests.rs` (`526d4985f`),
`pg/tax_rates_tests.rs` (`e82d99daf`) and `routes/memos_tests.rs`
(`a4305b6fb`); uncommitted lanes in other crates contribute none of
it. Every arm is the loud shape (eprintln skip line, return without
`pg-tests`, panic with it), the silent channel still measures 0, and
floor/membership are unchanged, so the baseline was re-pinned
112 → 128 in `e8739290f` (pathspec, nothing pushed) and
`verify-pg-tests-ran.py --self-test` passes again. Full suites under
the sync-lane lock against the disposable PG at 127.0.0.1:15432:
kasirmu-security `--all-features` 138 passed / 0 failed / 3 ignored
(+7 doctests); kasirmu-api `--all-features` 522 passed / 1 failed /
5 ignored, the failure being `pg_integration_rest_rls_non_owner`
killed by E57P01 "terminating connection due to administrator
command" during schema apply — the known shared-cluster transient —
and green in isolation (1 passed). Coverage, canonical protocol
(sequential, profraw-clean before each run, `--all-features`, dev
profile, full JSON to /tmp, twice per crate): kasirmu-api
6709/7349 = 91.29% lines (regions 88.04%), kasirmu-security
429/468 = 91.67% lines (regions 90.26%), both runs per crate
identical in totals and per-file summaries, phantom check clean
(no file denominator above its actual line count, no missing
files, 34 + 7 files all inside their own crate). Both crates clear
their targets: api +998 covered lines on a denominator grown by
38, security +15 on an unchanged denominator. One deviation,
recorded: the shared llvm-cov target was occupied by another
lane's bridge coverage run from 04:22 with no end in sight, so the
measurements used a dedicated target dir
(`/Volumes/External/cache/cargo-target-api-sec-final`) instead —
a fresh object set, which removes the stale-object phantom class
rather than inviting it; the api/security trees were clean and
byte-identical across all four runs (HEAD moved only in other
lanes' areas). The api coverage runs needed ten attempts to land
two greens: eight were killed by the same E57P01 transient (seven
times `pg_integration_rest_rls_non_owner`, once also a sales
refund-validation case), each profraw-cleaned and rerun, never
graded from a failed run. Floors were not edited in this lane;
both crates are now floorable at measured-minus-2 from these
numbers if that is wanted, subject to the per-crate-vs-workspace
caveat in `scripts/coverage-floors.json`.

**Commits:** `e8739290f` fix(gates): re-pin pg arm census 112 to 128
after api gap lanes (pathspec:
`scripts/verify/verify-pg-tests-ran.py` only). Nothing pushed.
This journal entry is appended uncommitted, prefix-preserving: the
file carries other lanes' uncommitted entries.

**Remaining risks / follow-ups:** The E57P01 connection terminations
on the shared disposable cluster are now frequent enough to kill
most full api runs (8 of 10 coverage attempts); whoever sweeps
stale throwaway databases is terminating live schema applies, and
that deserves a look before it starts masking a real failure.
Weakest api files are now `routes/users.rs` (75.8%) and
`pg/users.rs` (78.7%); security's remainder is `macos.rs` (70.6%)
and `test_helpers.rs` (46.4%).

## 2026-12-26 — kasirmu-plugin past 85: phantom denominator, two real bugs

**Problem:** kasirmu-plugin read 1324/2121 = 62.42% against the 85 platform/API target, but that denominator was phantom-era. Canonical re-measurement in an isolated target dir (shared llvm-cov target was busy with another lane's bridge run; per-file denominators sanity-checked against file sizes) gave the true start: 1324/1533 = 86.37% lines, 84.07% regions — already past target, covered lines identical to the phantom read. The remaining hole was manager.rs (401/533).

**Solution:** Four slices. (1) oz get_time/log allowed-path pins, apply_discount percent gate (mutation-proven), snapshot/hash/debug pins. (2) Legacy discount/tax hook results and oz.on/off owner scoping pinned; Red-first fix: fire_event held the hook registry lock while calling Lua, so a hook registering another hook deadlocked — hook list is now cloned and the lock dropped before dispatch, and hook lookup is raw (env.get followed __index into shared globals). (3) Red-first fix: duplicate archive filenames resolved through a HashMap scan whenever the filename index was shorter than the content map — exactly the duplicate case — so the documented first-wins rule was hash-order; non-empty index is now authoritative, scan kept only for a truly empty index. (4) Manifest single-string permission form, unreadable grants/signature files, unreadable-script hash marker, unsafe-script plugin skip, comma-CTE and insert-target SQL doors pinned.

**Commits:** f71f54703, 0d31f2ddd, de9761a29, eff7b47d5 (pathspec, nothing pushed; floors untouched).

**Test counts:** 268 passed / 1 skipped full crate, cargo check and rustfmt clean. Final canonical measurement twice identical: 1412/1533 = 92.11% lines, 2108/2335 = 90.28% regions. Floor ratchet proposal for the floors owner: 60.4 -> 90.1 (measured - 2 on the 1533 denominator).

**Remaining risks / follow-ups:** manager.rs tracing/error-map arms and registry-missing-env arms remain uncovered (not injectable without seams); fire_bridge_event still holds the bridge lock across dispatch, so a bridge callback calling oz.on/oz.off would deadlock — fixing that needs a kasirmu-lua bridge API that clones callbacks before firing, outside this crate's boundary.

## 2026-12-26 — kasirmu-lua bridge dispatch deadlock fixed

**Problem:** `fire_bridge_event` held the bridge lock across dispatch, so a bridge callback calling `oz.on`/`oz.off` deadlocked on the same non-reentrant mutex — the follow-up flagged by the plugin lane, same class as the `fire_event` fix in `0d31f2ddd`. Reproduced Red-first: callback calling `oz.off` then `oz.on` mid-dispatch timed out at 10s.

**Solution:** kasirmu-lua bridge gained `snapshot_callbacks` (resolves registry keys to cloned functions, retrieval failures kept as `Err` entries) and `fire_snapshot` (the existing partial-failure / all-fail dispatch contract); `fire` now composes the two. The plugin manager snapshots under the bridge lock, drops it, then dispatches unlocked. Snapshot semantics documented and pinned: a callback removed mid-dispatch still fires for the current event, one registered mid-dispatch applies from the next event. Duplicate-registration identity unchanged.

**Commits:** see pathspec commit for this entry (nothing pushed).

**Test counts:** kasirmu-lua 108 passed / 0 skipped, kasirmu-plugin 269 passed / 1 skipped, cargo check and rustfmt clean.

## 2026-12-26 — Thin-margin re-measure (local-api / kernel / cli)

Canonical per-crate measurement twice each at HEAD 89f2ec4bd, isolated target dir (shared target occupied by another lane), per-file denominators sanity-checked against physical file sizes — no phantom. All three above target, no code changes, no padding:

| crate | lines | line % | regions % | target |
|---|---|---|---|---|
| kasirmu-local-api | 473/555 | 85.23 | 79.05 | 85 |
| platform-kernel | 653/762 | 85.70 | 87.96 | 85 |
| kasirmu-cli | 4216/4870 | 86.57 | 83.28 | 80 |

Both runs identical per crate. local-api margin is thin (audit.rs 214/278 is the hole); kernel hole is lifecycle.rs 293/381. Floor proposals (measured-2, floors untouched): local-api 83.2, platform-kernel 83.7, kasirmu-cli 84.5 — none currently floored.

## 2026-12-26 — Stub modules coverage batch (giftcards / kitchen / promotions / purchasing)

**Problem:** The four documented SAFE stub modules had no canonical coverage number and no floor tier; the unmeasured list could not be closed without evidence.

**Solution:** Measurement only — canonical per-crate `cargo llvm-cov -p modules-<name> --all-features` twice each at HEAD 46ec61d49, isolated target dir (shared target occupied by other lanes), profraw clean before each run, per-file denominators sanity-checked against physical file sizes (lib.rs 21, error.rs 6 per crate — no phantom). All four are already at 100%, so no gap-close pins were added and no types were promoted.

| crate | lines | line % | regions % | tests |
|---|---|---|---|---|
| modules-giftcards | 27/27 | 100 | 100 | 8 passed |
| modules-kitchen | 27/27 | 100 | 100 | 8 passed |
| modules-promotions | 27/27 | 100 | 100 | 8 passed |
| modules-purchasing | 27/27 | 100 | 100 | 9 passed |

**Commits:** none (measurement only, nothing pushed, floors untouched). A floor at measured-2 would be 98.0 for each if the tier decision floors them; the small denominators mean one uncovered line moves the percentage by ~3.7 points, so any floor decision should weigh that volatility.

**Remaining risks:** Coverage is complete only because the stubs are lifecycle-only; the error taxonomy Db/NotFound arms carry no spanned lines and are unexercised, so promotion must add refusal-path tests with the domain logic rather than inheriting this number.

## 2026-12-26 — kasirmu-export coverage measured and closed past target

**Problem:** kasirmu-export had no canonical coverage measurement. First phantom-guarded per-crate read (isolated target dir, denominator sanity-checked per file): 883/1658 = 53.26% lines vs the 80 support target, holes in lib.rs (131/494), cloud_destination.rs (180/512), email_sender.rs (167/231); 118 tests.

**Solution:** Three disjoint refusal-path lanes, Red-first for bugs and mutation-proven pins otherwise. Real bugs fixed: bundle CSV formula injection + bare-CR tearing (48fba7e66); cloud export ignoring the enabled flag, blank/hostile Snowflake fields and non-https account URLs discovered only after password POST, blank BigQuery key as internal error (735fca1ee); SMTP builder accepting blank/control-char hosts, port 0, and half credential pairs silently downgrading to unauthenticated sending (d0bc66312, d4da67eaf). Pins: all 10 bundle CSV sections, custom-report builder contract, schedule stored-value refusals, NDJSON/sealing/identifier boundaries, pure cloud request shaping extracted and pinned incl. RS256 signing, schedule/ledger/filter edges.

**Commits:** 48fba7e66, 46ec61d49, daf1f7d6a, 7fa3dec7f, d908006cb, f6d145524, 735fca1ee, d0bc66312, aa9e921a2, 1b05c87b0, 6097b5cc4, d4da67eaf. Nothing pushed; floors untouched.

**Test counts:** 118 -> 218 passed / 0 skipped. Final canonical measurement twice identical denominators: 1631/1789 = 91.17% lines, 87.58% regions (lib 474/506, cloud_destination 505/614, email_sender 246/248, email_report 364/379). Proposed floor for the floors owner: 89.1 (measured-2 on the 1789 denominator).

**Remaining risks / follow-ups:** cloud HTTP send shells + GCP token exchange uncovered (~85 lines, needs stub-server seam or tokio dev-dep decision); non-date custom-report datasets silently ignore date bounds (pinned, owner ruling); stale section files remain when re-exporting an emptier bundle into the same directory; username-only SMTP configs now refuse instead of sending unauthenticated (intended fail-closed).

## 2026-12-26 — local-api + platform-kernel headroom: flush honesty fix, refusal pins

**Problem:** kasirmu-local-api (474/555 = 85.41%) and platform-kernel (653/762 = 85.70%) sat under a point above their 85 target. The uncovered clusters were refusal arms: audit loss paths in `audit.rs`, manifest/namespace/gated-subscribe refusals and fallback shutdown in `lifecycle.rs`. Writing the flush pin exposed a real defect: `flush_inner` read a dead audit writer as an idle sink — dropping the receiver returns queued rows' permits, so the capacity check reported success for accepted rows that were never written.

**Solution:** `flush_inner` now checks `tx.is_closed()` against the writer's shutdown flag before the idle check: vanished-with-queue returns `Err("audit writer is gone")`, drained-and-exited stays `Ok` (both pinned). Refusal pins assert the failure counter on the unavailable/shared-connection/no-runtime/panicking-target/closed-queue audit paths, and the error variant plus lifecycle completion on manifest mismatch, namespace grant without dependency, missing/circular resolution, stop_all fallback, service stop failure, and subscribe_gated legacy/refused/granted. Mutation-proven: Unavailable returning Ok, no-runtime count removed, gated refusal removed, and manifest mismatch check removed each fail their pin.

**Commits:** 4bf9c63e4 (local-api), b0d4aae6f (kernel). Nothing pushed; floors untouched.

**Test counts:** local-api 38 passed, kernel 175 + 9 passed. Final canonical measurement (isolated target, twice identical): local-api 511/563 = 90.76% lines, 85.56% regions; kernel 730/762 = 95.80% lines, 96.15% regions. Proposed floors for the floors owner: local-api 88.7, kernel 93.8 (measured-2).

**Remaining risks:** audit flush timeout arms (queue-full and reply-drain) remain uncovered — pinning them needs tokio test-util paused time, not currently a dependency; parked-queue overflow arm unpinned (global queue, parallel-test interference); pragma-error arms in `open`/`open_api_store_connection` not injectable without a seam.

## 2026-12-26 — modules remainder coverage: crm/loyalty/reporting/staff/terminal measured above target

**Problem:** The five remaining modules/support crates (target 80 per scripts/coverage-floors.json) had no fresh canonical numbers in this lane, so their standing against target and any floor proposal were unverified.

**Solution:** Measurement only, no code changes: canonical per-crate cargo llvm-cov --all-features in an isolated target dir, serialized after other coverage work, profraw clean before each run, per-file denominators sanity-checked against physical file sizes (no phantom), each crate run twice with identical denominators at HEAD 6afa637b4. All five sit above the 80 target, so no gap-close pins were written.

**Commits:** none. Nothing pushed; floors untouched.

**Test counts / coverage:** modules-crm 19 passed, 90/95 = 94.74% lines, 86.84% regions; modules-loyalty 26 passed, 95/100 = 95.00% lines, 81.68% regions; modules-reporting 11 passed, 21/24 = 87.50% lines and regions; modules-staff 23 passed, 73/78 = 93.59% lines, 82.88% regions; modules-terminal 18 passed, 55/59 = 93.22% lines, 83.12% regions. Proposed floors for the floors owner (measured-2, rounded down): crm 92.7, loyalty 93.0, reporting 85.5, staff 91.5, terminal 91.2.

**Remaining risks:** denominators are small (24-100 lines), so floors sit on volatile bases — one uncovered line is 1.0-4.2 points; reporting has the thinnest margin and its handlers.rs carries no spanned lines in the measurement. Region coverage trails line coverage (loyalty 81.68%), mostly repository error arms.

## 2026-12-26 — kasirmu-license first measurement and gap-close past 90

Ownership checked first: tree clean, only the policy-E extraction and a rustdoc commit had ever touched the crate; no security-lane activity there. First canonical measurement (isolated target dir, phantom guard, twice identical): **298/814 = 36.61% lines, 32.77% regions**, 70 tests — the HTTP doors (ping/activate/renew/status/pause/resume), attestation probe/ladder and CRL fetch had no in-crate wire coverage. Tier proposal: Critical-adjacent, target 90.

Four pathspec commits, nothing pushed, floors untouched: `12acb58e2` base-url seams for the six HTTP doors plus loopback-stub wire tests (credential in Authorization header, never body; bad-signature refusal mutation-proven by removing activate verification); `cb87715db` attestation probe/ladder wire walk (404 advances, 429 never contacts rung 2 — mutation-proven via advances_ladder) and a guard so only compiled origins may pin the attested-origin cache; `9c79df108` CRL verification/cache/fetch (hashed-entry revocation mutation-proven); `e74ee0a27` malformed-body refusal arms and the public doors driven in a child process with the env override pointed at the stub, pinning override precedence end-to-end without mutating process-global env.

Final canonical measurement twice identical: **832/876 = 94.98% lines, 95.08% regions**, 88 passed. Proposed floor for the floors owner: 92.9 (measured-2) at target 90. Remains: client-construction failure arms and embedded-key error arms, not injectable without seams; attestation.rs 89.34% is the thinnest file.

## 2026-12-26 — plugin guide tax:write permission gates (doc lane)

Security-lane handoff folded in: the uncommitted permission-table update in
`docs/guides/developer/plugin-guide.md` (new `tax:write` + legacy-hook
mapping from `e14989ae7`) verified against `crates/kasirmu-plugin`
manager/manifest — `validate_order` requires `cart:read`, `apply_discount`
`cart:write`, `calc_line_tax` `tax:write`; `tax:read` no longer arms the
rate override, and an ungranted plugin is not consulted for that hook.
Guide completed beyond the table: not-consulted semantics, migration note
for existing tax plugins (declare + operator grant + re-sign, since the
signature covers the declared permission set), permission column on the
legacy-hook table, troubleshooting row. Committed `7388a6f45` via
docs-commit (records→docs index regen on HEAD materialization; journal and
api-client drift excluded). Nothing pushed.

## 2026-12-26 — re-measure batch: crypto/media/sales/tax/currency/inventory (coverage lane)

All six trees clean before measuring; canonical per-crate llvm-cov
--all-features, isolated target dir (shared target occupied by a bridge
run), profraw clean before each run, twice identical per crate at HEAD
7388a6f45, per-file denominators sanity-checked against physical file
sizes (no phantom). All above target, so measurement only, no code
changes, nothing pushed, floors untouched. kasirmu-crypto 532/561 =
94.83% lines (93.00 regions, target 90, 58 tests); kasirmu-media
444/451 = 98.45% (97.81 regions, target 80, 88 tests); modules-sales
234/255 = 91.76% (84.82 regions, target 90, 40 tests); modules-tax
73/78 = 93.59% (82.73 regions, target 90, 32 tests); modules-currency
399/414 = 96.38% (83.04 regions, target 90, 84 tests);
modules-inventory 187/203 = 92.12% (87.54 regions, target 90,
51 tests). Proposed floors (measured-2, rounded down) for the floors
owner: crypto 92.8 (from 91.7), media 96.4 (new); sales 89.7, tax
91.5 and currency 94.3 already sit at measured-2, unchanged;
inventory measured-2 is 90.1 but the floors file records its per-crate
figure as not evidence to raise (canonical workspace run decides), so
no ratchet proposed for it from this measurement.

- 2026-12-26 tier audit (read-only, nothing pushed): kasirmu-test-support 273 lines, test-only dev-dependency of 16 crates, measured 94/95 = 98.95% lines twice identical (isolated target, denominator sane vs file size); recommendation exempt-from-tier as test infrastructure, optional floor 96.9 if the maintainer prefers a ratchet. apps/cloud-server (kasirmu-cloud) 46,491 lines across 71 files (~21k production, 581 tests), production sync/webhook/payment server, clean but actively committed by the security lane, so not measured here; neither crate is in any tier or floor in scripts/coverage-floors.json, yet both are inside the workspace coverage command (only app/mobile shells excluded). Recommendation: cloud-server into critical_90 with floor measured-2 from its first canonical run by its owning lane; not exempt.

## 2026-12-26 — kasirmu-lua bridge dispatch deadlock fixed

**Problem:** `fire_bridge_event` held the bridge lock across dispatch, so a bridge callback calling `oz.on`/`oz.off` deadlocked on the same non-reentrant mutex — the follow-up flagged by the plugin lane, same class as the `fire_event` fix in `0d31f2ddd`. Reproduced Red-first: callback calling `oz.off` then `oz.on` mid-dispatch timed out at 10s.

**Solution:** kasirmu-lua bridge gained `snapshot_callbacks` (resolves registry keys to cloned functions, retrieval failures kept as `Err` entries) and `fire_snapshot` (the existing partial-failure / all-fail dispatch contract); `fire` now composes the two. The plugin manager snapshots under the bridge lock, drops it, then dispatches unlocked. Snapshot semantics documented and pinned: a callback removed mid-dispatch still fires for the current event, one registered mid-dispatch applies from the next event. Duplicate-registration identity unchanged.

**Commits:** see pathspec commit for this entry (nothing pushed).

**Test counts:** kasirmu-lua 108 passed / 0 skipped, kasirmu-plugin 269 passed / 1 skipped, cargo check and rustfmt clean.

## 2026-12-26 — cite-lines red cleared: 35 drifted + 1 symbol-gone (doc auditor)

Pre-existing lane drift at `beacabb12` (still 35+1 at the moved HEADs it was
re-derived against): every citation repointed by symbol/context, never the
checker "actually" heuristic alone — that heuristic was wrong for the tablet
sync/settings shims (bodies delegated to the bridge; `set_sync_api_key` saves
are bridge call sites now), the Lua `set_hook` poison arm vs the budget-hook
install, and the Android JDK step. Symbol-gone was the desktop restore
reader: `read_candidate_path` is `read_request` now, tablet twin keeps the
old name; runbook trued. Adjacent pragma-masked stale coordinates in the same
paragraphs fixed with their pragmas (typed setter writes, core facade,
`set_pg_sync_password`, ARCHITECTURE live router band 340-474; the 2026-10-11
stamp kept verbatim under a dead-ref pragma). Legacy Lua hook tables in
`crates/kasirmu-lua/README.md` and the `lib.rs` module doc (comment-only, no
line shift) gained the permission column the plugin manager enforces
(`apply_discount` cart:write, `calc_line_tax` tax:write, `validate_order`
cart:read; ungranted plugin not consulted). Committed `6cb9d5b46` pathspec
(19 files, docs index regenerated on HEAD materialization), plus
`87715f452` for one further drift the audit-chain landing introduced under
it (`SWEEP_MARKER_KEY` audit.rs:584→790, insert/remove ranges re-derived);
journal entry batched uncommitted. Nothing pushed. Archive-graded scoreboard at the
commit: cite-lines 438/438 graded OK, 0 drifted, 0 symbol-gone (advisory
strong 3 / weak 2 residue, the extra strong from the audit landing), docs index current, records OK,
adr-status 0, ci-docs-drift 0, agents-mirrors OK, gate-runners 154/154,
audit-stamps OK. Dead-refs in archive reads 50 unresolved, identical on
pristine HEAD archive (build-output paths absent from `git archive`), not
introduced here.

## Canonical workspace coverage measurement (2026-12-26 ~05:03–06:32 WIB)

Measurement only; no code or floor edits in this lane, nothing pushed. CI command mirrored (`cargo llvm-cov nextest --workspace --all-features --exclude kasirmu-app --exclude kasirmu-mobile --json`), deviations: dedicated fresh CARGO_TARGET_DIR (phantom-class elimination), disposable Postgres on 127.0.0.1:15432, RUSTFLAGS omitted, `--ignore-run-fail` on producing runs because the shared tree carried in-flight lane breakage (first attempts aborted on compile errors in tombstone/bridge/cloud work; CI form produces no JSON then). Two valid full-workspace JSONs produced (~06:11 and ~06:32 WIB); HEAD moved throughout (7388a6f45 → b925cc673) and the tree stayed dirty with other lanes, so this is a moving-tree snapshot, not a settled-tree declaration. Suites: 13,332 passed/53 failed/16 skipped, then 13,378 passed/31 failed/16 skipped — suite-green condition not met; failures in cloud PG integration, bridge/cli/platform-core/sync in-flight tests. Phantom sanity clean (0 denominators above file size). Floors verifier OK on both JSONs (floors ratcheted 14 → 27 by the team-leader lane during the window).

Verdict: 32 of 34 in-scope crates meet tier targets (critical 90 / platform-API 85 / modules-support 80 / foundation 97). Below: kasirmu-bridge 79.22% (18485/23333) vs 85 and kasirmu-core 88.71–88.87% vs 90. Foundation 99.17% canonically (per-crate diagnostic undercounted cross-crate exercise); platform-sync 90.74% both runs, consistent with per-crate 90.80%. Workspace total informational 86.88–86.93%. kasirmu-license 93.33–94.66% remains tier-unmapped. Remaining loose floors vs measured: modules-inventory 76.0, kasirmu-core 81.0, kasirmu-bridge 71.1→77.3 during window; eight above-target crates still unfloored. Full table saved in the goal workspace hidden_files/canonical-workspace-2026-12-26.md. Formal goal declaration still needs bridge/core at target plus a settled-tree, suite-green rerun.

## 2026-12-26 kasirmu-cloud first coverage measurement (measurement only)

- Tier critical_90 (ruled 2026-12-26, already recorded in scripts/coverage-floors.json); no floor set by this slice.
- Ownership: tree was dirty at 06:26 WIB (8 files, production-posture slice); waited, slice landed as 6cc81911c, tree clean and llvm-cov quiet before measuring. Nothing pushed, floors untouched.
- Command (twice, isolated CARGO_TARGET_DIR=/Volumes/External/cache/cargo-target-cloud-20261226, profraw clean before each): cargo llvm-cov -p kasirmu-cloud --all-features --ignore-run-fail --json. HEAD d17bd9d46 / c67bce8cd (cloud tree identical/clean both runs).
- Result twice identical: 8565/11118 = 77.04% lines, 12001/16006 = 74.98% regions, 37 files. Tests 566 passed / 15 failed / 1 ignored in the bin suite plus 18 integration passed, both runs.
- All 15 failures are pg_integration tests against the shared local dev Postgres (localhost:15432 fallback): migration error operator does not exist: boolean = integer (SQLSTATE 42883), plus one health RLS column deserialise panic. The number is therefore depressed and not floor evidence until a PG-clean rerun (fresh database or CI service). Provisional measured-2 would be 75.0; gap to 90 target is about 1442 covered lines.
- Largest uncovered: webhooks.rs 292 (656/948), outbound_webhooks.rs 248 (560/808), main.rs 240 (274/514), sync_store/conflicts.rs 187 (729/916), outbox.rs 177 (151/328), midtrans_ledger.rs 134 (108/242), quota_detector.rs 134 (287/421), email_pg/queue_worker.rs 126 (249/375), redis_backend.rs 107 (17/124), migrate_sqlite_to_pg bin 113 combined.
- Gap-close plan: PG-clean rerun first (recovers PG arms), then webhook/outbound refusal+delivery arms, main boot/health arms, outbox/midtrans_ledger/quota pure doors, redis backend seam or documented exclusion decision, migration bin fixture run.

## 2026-12-26 — Documentation stewardship: security remediation recorded, citations repointed

Serialized edit lane over the shared checkout (HEAD moving throughout;
every edit re-derived at edit time, pathspec commits only, nothing
pushed, website untouched). Citation repoints: runbook typed setters
and migrations-test incident, core/currency/settings/sync READMEs,
data-residency audit sweep, vps-migration redirect guard (re-derived
at HEAD `config.rs:338-340`, not the prep figure), APP_STORE deploy
gate, license DEPLOY origins; the core README redis coordinate is a
dated stamp, annotated/suppressed rather than falsified, with the
live paragraph carrying `lib.rs:418`. A second drift wave from the
cloud config/main/compose landings (12 citations) and the mobile
restore-pin landing (3 runbook citations) was repointed in the same
lane. Security landings recorded where they belong: PocketBase
superuser sweep as Deviation 3 in the license-server ADR (the old
rules were any-authenticated, not admin-only), pre-hijack closure and
session revocation/30-day cap in ADR-54, export revoked-proof plus
backup-pair and `set_setting` deletion in ADR-58 (status harmonised
to Implemented with the un-revoke residual; §2.5 window-arm text
corrected to built), scanning legs in ci-pipeline/PCI/security-plan
M7 (landed in altered form, allowlist expiry 2027-01-25, ruleset
promotion pending), Stripe allowlist in the sync-plan ADR, env rows
in go-live and runbook, restore `candidate_sha256` pin in upgrade
procedure and runbook §11.1 (mobile twin landed same day,
`1851df0bb`), lua per-invocation budget in plugin guide and root
ARCHITECTURE, keyed audit chain in ADR-65/PCI/retention, settings
caps in ADR-51/52, api-reference `set_setting` and backup-pair lines
deleted. Register: BR-S1 struck closed with history kept
(`bda0832be`+`f8ae3371a`+`769b968e9`), twelve dated entries for the
remediation landings, annotations on RESTORE-EMPTY-CANDIDATE-01,
AUDIT-RATELIMIT-01 and BR-S6, census updated in the same commits
(H2 12 open/20 partial; restore-pin and audit-startup mobile twins landed same day and closed). Plans README active count 10 → 12. Stale
cohort skipped — tree not quiet; owed slice list stands. Yellows:
bridge `set_setting` body residue,
30-second exchange code, scanning ruleset promotion, allowlist
expiry 2027-01-25. Archive-graded scoreboard at `c0ebd767a`: 12/12
green — docs index current (1032), records OK (715/77 ADRs),
adr-status 0, cite-lines 435/435 graded OK 0 drifted (13 ungraded),
audit-stamps OK, ci-docs-drift 0, agents-mirrors OK, docs-budget
OK, gate-runners OK, plan-citations clean, register-hygiene OK,
selftests-wired OK. Name sweep zero in touched files. Journal
appended uncommitted; no rotation.

## 2026-12-26 — floor-evidence measure: kasirmu-logging + modules-settings

Canonical per-crate llvm-cov (--all-features, dev profile, profraw clean
before each run, isolated target dir while a bridge coverage run occupied
the shared target; per-file denominators sanity-checked against physical
file sizes, no phantom), twice identical per crate at HEAD bfb42c1a5.
kasirmu-logging 501/620 = 80.81% lines (77.78% regions, 81 tests) vs
modules/support target 80 — above, thin margin; hole lib.rs 229/299.
Proposed floor 78.8 (measured-2). modules-settings 96/106 = 90.57%
lines (91.27% regions, 26 tests) vs 80 — above comfortably. Proposed
floor 88.5 (measured-2). Measurement only, no code changes, floors
untouched, nothing pushed.

## 2026-12-26 — kasirmu-logging headroom: 80.81 -> 92.90

Global-subscriber init doors (try_init/try_init_json success arms and the documented-panic wrappers) were unreachable in-process once another test won the subscriber race, so they are now driven in fresh child processes of the test binary: text/JSON stdout, text/JSON file (marker verified in the log file, JSON records verified), file-or-stdout with a usable dir, duplicate try_* refusing as InitFailed, and duplicate init() panicking with the documented message (mutation-proven). Sweep-failure reporting and retention-off install pinned as quiet no-ops. Commit d6d5ab150, 85 tests passed, canonical per-crate coverage 576/620 = 92.90% lines (90.19% regions) twice identical, isolated target, denominator unchanged at 620. Nothing pushed; floors untouched, proposed floor 90.9 (measured-2).

## 2026-12-26 — kasirmu-security headroom: 90.98 -> 92.01

**Problem:** kasirmu-security sat at 444/488 = 90.98% lines (90.19%
regions) against the Critical 90 target — a thin +0.98 margin, floor
89.6. Full-JSON holes: macos.rs real Security-framework backend
(20 lines, only the ignored real-keychain tests reach it),
test_helpers.rs (15, cfg(test) helpers used by platform/ignored
tests), install_key.rs and lib.rs RNG-error spans, and the
never-called off-Android `AndroidKeyring::new` refusal (5 lines),
plus uncovered read-failure `?` branches in the install-key rotation
entry points and the trait-default staged rotation.

**Solution:** Six mutation-proven pins, no production change. The
off-Android constructor refuses `KeyUnavailable` instead of falling
back (android.rs now 20/20). Install-key read failures are never
absence: parked-key read in `resolve_previous_install_key`, both
slot reads in `begin_install_key_rotation` (nothing written), and
the current-slot read in `resume_install_key_rotation` (slots
unchanged, not misreported as interrupted-before-promotion) — via a
new targeted `fail_get_on` on the existing failing keyring. Trait
rotation: staging-timestamp write failure joins the early-failure
matrix, an unreadable current key refuses the promote with archive
intact, and a timestamp-write failure after promote surfaces with
the new key already current and the outgoing key archived.
Mutation proof: constructor error-variant swap, parked-read
`unwrap_or(None)`, and swallowed timestamp write each failed their
pin and were reverted exactly.

**Commits:** a69a9092f (test-only, pathspec, nothing pushed).

**Test counts:** 141 -> 147 passed, 3 ignored (real-keychain),
7 doctests; rustfmt --check clean, cargo check clean. Coverage
measured twice before and twice after in an isolated target dir
(shared target occupied by bridge/core lanes), denominators
identical at 488 both sides, per-file denominators sane against
file sizes: 444/488 = 90.98% (regions 671/744 = 90.19%) ->
449/488 = 92.01% (regions 680/744 = 91.40%).

**Remaining risks:** The 39 uncovered lines are the real-keychain
backend forwarding (macos.rs 48/68; reachable only by un-ignoring
tests that touch a real login keychain — an owner decision, not a
test gap to pad), cfg(test) helpers, and RNG/`default_keyring`
error spans with no reachable trigger. Proposed floor ratchet for
the team-leader lane: 89.6 -> 90.0 (measured 92.01 minus 2).

## 2026-12-26 — dev-machine tuning: stale target prune + cargo jobs cap

Owner-authorized tuning on the dev Mac (M4 Pro 12c/24GB, load 30-45 at start).
Inventory: shared /Volumes/External/cache/cargo-target 291G (debug 285G, of
which incremental 240G across 6,603 dirs), repo target/ 30G, 15 isolated
cargo-target-* dirs totalling ~51G, sccache 6.7/50G (Rust hit 41.7%,
incremental dev profile by design). cargo-sweep not installed.

Pruned only verified-stale (>24h untouched, no active process via ps/lsof):
cargo-target-audit 22G and cargo-target-cold 1.2G (both Dec 24), 940
incremental dirs older than 24h (~21.8G), and three Dec-23 isolated dirs
inside repo target/ (~4.7G). External volume used 360Gi -> 326Gi (~34Gi
reclaimed by df; du totals differ under APFS). Shared target and repo
target/ left intact: lanes actively compiling (bridge/core/mobile tests in
flight); today's isolated dirs (canonical/cloud/core/laneA/export/plugin/
logging-settings/sec-cov/stubs/thinmargin/api-sec-final, ~28G) kept for
their lanes. Worktree targets negligible (2.1M/40K).

Cap: ~/.cargo/config.toml jobs 10 -> 6 (backup config.toml.bak-20261226).
Rationale: 12 cores with many parallel lanes; per-build jobs=10 oversubscribes
~4x at observed load and pressures 24GB RAM; 6 keeps single-lane builds near
full speed while parallel throughput and memory headroom improve. Running
builds keep the old setting. Verified: cargo check -p kasirmu-test-support
green in 7.83s under load, memory free 60%, sccache healthy.

Recommendations: periodic (weekly) stale-incremental + isolated-dir sweep,
ideally cargo-sweep in a quiet window for the shared target; the 240G
incremental churn is the structural bloat (hash variants per lane/feature
set), so a scheduled sweep matters more than one-off prunes. RAM 24GB is
the binding constraint for parallel lanes, not CPU or disk.

## 2026-12-26 — kasirmu-core recovery + provisioning: currency canonicalisation, refusal pins

**Problem:** `provision_device` validated the currency through a parser that
trims and upper-cases, then stored the raw argument — `" idr "` was persisted
verbatim where readers compare `"IDR"`, so a provisioned store could carry a
currency code nothing else recognises. Recovery/provisioning refusal paths
(mid-transaction rollback, missing core column, sidecar aliasing, empty
required fields) also lacked pins.

**Solution:** Canonicalise the currency once in `provision_device`
(trim + ASCII upper-case on a cloned args) so location, sample products and
store default all store the judged code; doc comment now names the currency
and terminal-id refusals. Fourteen tests appended across
`provisioning_tests.rs` (+5), `recovery_gate_tests.rs` (+5) and
`recovery_inline_tests.rs` (+4): canonical storage, empty-field refusals by
name writing nothing, mid-transaction rollback of location/workspaces/marker,
retail sample + unknown tax preset, idempotent relink, undecodable migration
ids, missing core column, missing path/directory, non-date migration ids,
candidate sha256, restore onto absent live path, missing-directory rollback,
snapshot-path-is-directory refusal, and sidecar-alias target recognition.

**Commits:** pathspec commit of the four files above only (hash in the lane
report); journal left uncommitted with the shared append-only file. Nothing
pushed; floors and scripts untouched.

**Test counts:** `cargo test -p kasirmu-core --lib provisioning` 45 passed,
`recovery` 39 passed (`RUSTC_WRAPPER=` — sccache absent on this machine);
`rustfmt --check --edition 2024` clean on all four files after formatting the
new hunks. Mutation-proven, each restored hash-identical: rollback→commit
killed by the mid-transaction rollback test, missing-column check disabled
killed by the missing-core-column test, `-wal` dropped from
`path_targets_live_database` killed by the sidecar-alias test.

**Remaining risks:** kasirmu-core coverage still below the 90 critical target
per the canonical measurement; this slice pins behaviour, it does not close
that gap by itself. Currency canonicalisation covers the provisioning door
only — other writers of currency fields were not audited here.

## 2026-12-26 — modules-sales coherence refusals: 91.76 -> 94.98

**Problem:** modules-sales sat at 234/255 = 91.76% lines (84.82% regions)
against the 90 critical target — thin margin, clean tree, while bridge/core
were actively owned and platform-sync had a lane lock waiter. The uncovered
lines were refusal arms, and probing them exposed real silent-success bugs
in `create_sale_tx`: money in a foreign currency (header total/subtotal/
tax, or any line amount) persisted and read back re-denominated into the
sale currency at par, because the header stores minor units beside
`sale.currency` and `load_lines` stamps the header currency on every line;
a `line_count` disagreeing with the inserted lines persisted verbatim as a
stored lie; a line keyed to another sale failed only as a raw FK Db error
after the header INSERT had already landed in the caller's transaction.
`get_sale`'s fail-closed corrupt-status arm (MSL-1) was also unpinned —
only the update door had the test.

**Solution:** Red first (currency and line_count tests failed with the sale
silently persisted; the mis-keyed line failed as Db FK, not Validation),
then `validate_sale_coherence` runs before the first INSERT in
`create_sale_tx`: line_count must equal the line count, every header and
line Money must be in the sale currency, and every line must be keyed to
the sale — each a named Validation refusal, and committing the caller's
transaction after a refusal leaves both tables empty. Pins added:
`get_sale` refuses the schema-permitted but enum-unreadable `refunded`
status; duplicate sale id refuses as namespace Db with the original intact;
duplicate line id surfaces Db and rollback leaves no orphan header.
Mutation-proven: removing the validation call fails all three coherence
tests, and defaulting the corrupt status to Pending fails the read pin;
both reverted hash-identical.

**Commits:** 2f92a4747 (pathspec, nothing pushed; journal left uncommitted).

**Test counts:** 40 -> 46 passed (34 -> 40 unit + 6 boundary), rustfmt
--check clean, cargo check clean. Coverage measured twice before and twice
after in an isolated target dir (shared target occupied by bridge/core
lanes, jobs capped at 2), denominators identical within each pair and
sane against file sizes: 234/255 = 91.76% (regions 324/382 = 84.82%) ->
284/299 = 94.98% (regions 362/413 = 87.65%). Proposed floor ratchet for
the team-leader lane: 89.7 -> 92.9 (measured 94.98 minus 2).

**Remaining risks:** Uncovered remainder is the `SalesModule::default`
impl (3 lines), the corrupt-cart arm in `process_checkout` (no reachable
trigger without an overflowing cart total), and repository error arms
behind prepare/query failures plus the CAS-conflict arm, which needs a
concurrent writer or trigger seam to reach honestly. The core twin
(`sales_crud.rs`/`sales_checkout.rs`) trusts the same coherence; whether
it should refuse identically is a core-lane decision, noted not taken here.

## kasirmu-cloud first coverage measurement (2026-12-26)

First canonical-protocol measurement of apps/cloud-server (kasirmu-cloud, Critical target 90, no floor yet), measurement only, nothing pushed, floors untouched. Isolated target dir, full llvm-cov clean first, dev profile, --all-features (pg-tests on, local PG at 15432), twice identical: 8578/11193 = 76.64% lines, 12023/16136 = 74.51% regions, 37 files, denominator sanity-checked against physical file sizes (no phantom). HEAD moved 938cd8923 to deb62aa2c during the window (other lanes); apps/cloud-server tree clean throughout. Caveat: suite not green locally -- 572 passed / 15 failed / 1 ignored in the bin suite both runs, all 15 PG-integration failures against the shared local PG (migration error boolean = integer, schema drift in the shared base DB), so measurement used --ignore-run-fail; CI with a fresh postgres:17 service may read higher. Proposed first floor 74.6 (measured minus 2) for the team-leader lane, ideally confirmed against a green-suite run. Gap to 90 is +1496 covered lines; largest uncovered clusters: webhooks.rs 292, outbound_webhooks.rs 248, main.rs 245, sync_store/conflicts.rs 187, outbox.rs 177, quota_detector.rs 134, midtrans_ledger.rs 134, email_pg/queue_worker.rs 126, redis_backend.rs 107 (13.7%), sync_store/pg.rs 89.

## 2026-12-26 — Sales lifecycle + tax money cluster: negative-charge refusal was post-mutation

**Problem:** Wave-2 coverage lane on `db/sales_lifecycle.rs` (587/699),
`db/sales.rs` (450/496) and `db/sales_tax.rs` (293/340) from
`/tmp/core-laneA-20261226-full.json`; all three clean at lane start
(the earlier specta dirt on `sales.rs` was gone), dirty
customers/mod/receivables files untouched. Writing the refusal pins
found a real bug: `compute_sale_tax` checked negative tip/service
charge only AFTER the line loop, so the refusal left the caller
holding a half-taxed `Sale` — line tax stamped, exclusive tax already
folded into `total` (measured: total 10000 → 11000 before the error).
A corrected retry would double-count the exclusive tax. The sibling
refusals (negative line total, Lua bps ceiling) already document a
pre-pass, no-partial-mutation contract; the charge check was the one
door that broke it.

**Solution:** Moved the tip/service sign checks and the charge-sum
overflow check into that pre-pass (only folding the sum into `total`
stays after the TAX-06 correction); red first
(`negative_charge_refusal_leaves_the_sale_unmutated` failed on the
mutated total), then green. 22 new tests pin the cluster's state and
money doors with variant + DB-unchanged assertions:
`finalize_sale_in_tx` commit/replay/rollback/voided/missing,
six malformed `deduction_locations` shapes, refunded-pending
void refusal + reaper skipping it while voiding a stale sibling,
`void_sale` on pending, shortfall-door negative-split and gift-card
refusals (MONEY-04 parity), workspace-instance resolution deduction,
BOM ingredient shortfall warning (partial and zero stock) and
requirement overflow, garbage line currency rollback, fully-refunded
finalize accruing no spend; tax charge/exclusive-total/cart
accumulation overflows, mixed-currency line refusals on both arms,
inactive assigned product/category rates falling through to the
default instead of zeroing tax; `compute_line_tax` divisor/rounding
overflow by field, bounded export windows including only completed
sales, held-cart listing partition, barcode unknown/duplicate, and
held-cart DB failures surfacing as `Db`. Deliberately not padded:
exclusive/sale-tax accumulation overflow is unreachable below
~10k lines (per-line tax is numerator-bounded), and the cash-split
overflow branch in `validate_payment_splits_cover_total` is dead
(cash ⊆ sum, checked first) — both noted, neither chased.

**Commits:** 9b37365db (pathspec, 4 files, nothing pushed; first
attempt lost a HEAD race to a concurrent lane commit and was retried
clean). This journal entry is append-only in the working tree: the
journal file already carried other lanes' uncommitted entries, so it
was not swept into the pathspec commit.

**Test counts:** 22 new tests, all green; scoped cluster run
`db::sales::` 285 passed; rustfmt --check clean on the four files;
wtree-guard clean. Mutation proofs, each failed its pin and was
reverted exactly: dropping `status = 'pending'` from
`finalize_sale_in_tx` (both finalize tests failed), weakening the
refunded-pending guard to `refunds > 999`, and returning early on an
all-inactive product rate assignment. Coverage gain is estimated
(~90–110 previously uncovered lines across the three files, incl.
the whole `finalize_sale_in_tx` body and the malformed-provenance
branches), not measured — canonical re-measurement owns the number.

**Remaining risks:** Overflow refusals mid-loop (exclusive-tax
accumulation, total folding) can still leave earlier lines stamped on
the caller's `Sale`; only the charge doors were made pre-pass-clean
here, since staging the whole computation is a larger change than
this lane's slice. Mixed-currency line tax refuses under the
"line tax overflow" message — the refusal is right, the wording is
not, and is left for a wording pass rather than pinned. The
10,300-line cart-tax overflow pin costs ~0.27s, the slowest test in
the cluster.

## 2026-12-26 — kasirmu-core settings wave-2 core-door pins

**Problem:** `crates/kasirmu-core/src/settings.rs` was the crate's largest
uncovered file (259/599 lines in the per-crate baseline): the ingest-policy,
origin-stamp, exportable-load, validated-value and batch-tracked doors had
no pins at the kasirmu-core facade other lanes call, and most typed
accessors were uncovered in this crate, so a swapped delegation or a policy
collapsed to TrustedLocal would pass this crate's suite.

**Solution:** Test-only slice in `settings_tests.rs` (16 new tests):
RemoteSync/PortablePackage/TrustedLocal refusals for hazard, credential,
manager-owned and destination keys with stored values asserted unchanged;
policy batch skip-and-continue inside a caller transaction plus rollback on
drop; stamp ordering (stale loses, equal-instant terminal tiebreak,
same-terminal reland, hazard loses at any stamp) with `origin_stamp`
readback; `load_exportable` exclusions against unfiltered `load_all`;
`validated_value` canonicalisation and field-named Validation refusals;
tracked/batch-tracked credential and typed-garbage refusals aborting before
any sibling write; distinct-sentinel roundtrips (defaults, raw keys,
encrypted-at-rest raw values, corrupt-row refusals) for store identity,
receipt, printer, scanner, credit, Redis, rate-sync, PG-sync, brand, sync,
currency-display and secret families; missing-table Platform surfacing.
Mutation proof: collapsing `set_with_policy` to TrustedLocal and
cross-wiring `get_store_branch` to the logo getter each failed their pin;
`settings.rs` restored hash-identical, no production change.

**Commits:** 502a34a67 (test-only, pathspec, nothing pushed).

**Test counts:** 16 new tests (39 total in settings_tests.rs); scoped
`settings::tests` run green; rustfmt --check clean. Coverage not
re-measured this slice (shared-tree suite); estimated gain is most of the
file's previously uncovered delegation lines.

**Remaining risks:** Error-branch regions on already-covered delegations
and any accessor added later without a core-door pin; per-crate coverage
re-measurement belongs to the lane that next runs the canonical suite.

## 2026-12-26 cloud main.rs boot doors (Coding Agent #1)

- Child-process startup tests 3 -> 11: redirect-only without URL, invalid sync version floor, empty admin key, non-affirmative waiver values, --validate-config bad/clean, unwritable DB path, full boot serving /health. Mutation-proven (redirect gate removal failed its pin, restored). main.rs 286/531 -> 318/531, cloud total 8692/11195 = 77.64 twice identical (includes concurrent webhooks lane). Nothing pushed.

## 2026-12-26 — Wave-2 core: stock counts / transfers / inventory refusals

**Problem:** The cluster carried 261 uncovered summary lines
(stock_counts 133, stock_transfers 83, inventory 45) concentrated in
refusal and rollback arms: closed-count line doors, variance
validation, lost lifecycle claims, multi-line atomicity, and
Db-vs-absence read discipline.

**Solution:** 32 behaviour tests (12 counts, 11 transfers, 9
inventory) pinning lifecycle guards, field-named quantity/variance
refusals, insufficient-stock and bogus-line rollback of earlier
lines, IGNORE-trigger lost claims on every lifecycle door, surplus
crediting the default location, shrink waterfalling across holders,
workspace-binding replace atomicity, and threshold upsert/failure
state. Three smallest bug fixes the tests exposed, each Red first:
`create_transfer` refused a non-positive line qty only via the schema
CHECK (opaque Db) while `add_transfer_line`/`send_transfer` answer
Validation{field: qty}; `complete_stock_count` failed with a NULL
`previous_qty` Db error for a product with neither a stock_summary
nor a legacy inventory row, so found stock could never be counted in;
inventory location create/update mapped every ConstraintViolation to
the name Conflict, mislabelling CHECK/FK/trigger failures.

**Commits:** 132c19fd2 (pathspec, six files; not pushed).

**Test counts:** stock_counts 40/40, stock_transfers 46/46, inventory
66/66 via scoped test-tdd.sh immediately before commit; rustfmt
clean. Full-crate run reached 1381 passed with one failure in another
lane's in-flight products_crud test, out of scope. Mutation-proved:
disabling the count difference guard and the receive-decrease guard
each failed exactly its pinning test; restored hash-identical. The
three bug fixes were each observed Red before the fix.

**Remaining risks:** Uncovered residue is mostly unreachable arms
(commit/rollback-failure warnings, final get-after-commit None,
sort_order overflow, difference overflow behind the non-negative
guards) and the warehouse-quota count error. No coverage re-measure
was run in the shared dirty tree; gain is an estimate only.

## 2026-12-26 — cloud outbox + midtrans_ledger state pins (Coding Agent #1 lane)

- Commit `c1729e9c7` (pathspec, nothing pushed): outbox backoff saturates for huge attempt counts — wrapping arithmetic turned attempt >= 63 into a past deadline (overflow checks off in dev), re-arming tight retry; Red first, fixed with saturating pow/mul capped at 1h.
- 17 new pins: outbox priority ordering, batch cap, terminal rows never redelivered, success clears last_error, spent-budget dead-letter, broken-schema error doors, concurrent drains deliver once; ledger single-field collisions each refuse, replay after settlement keeps terminal status, capture terminal, non-terminal movement, unknown-order mark creates nothing, write-door errors, vanished-row replay.
- Mutations killed: priority ASC, dropping currency from replay comparison (restored exact). Suite outbox+ledger 42 passed pre-commit; rustfmt clean.
- Coverage isolated target, twice identical per file: outbox 151/328 -> 155/330, midtrans_ledger 108/242 -> 113/242; crate total 77.63-77.64% (webhooks lane landing meanwhile; PG suite still ignore-run-fail locally). Remaining uncovered in both files is overwhelmingly the Postgres arms.

## 2026-12-26 — cloud gap-close slice 1: webhooks refusal arms

apps/cloud-server (kasirmu-cloud, Critical 90) webhooks slice, nothing pushed, floors untouched. Commits 4a4e74cec (webhooks_tests +242) and 750145e56 (outbound_webhooks_tests +134), pathspec, test files only. Pins: Stripe/Square signature malformed matrix incl. validly-signed out-of-window replay refusal, base64 decoder contract, subscription status/price-binding matrix (newer pricing shape, empty allowlist fail-closed), unconfigured secrets/URL 500s, signed-garbage and missing payment-id 400s; outbound registry doors refuse on missing table (never empty), fanout refuses unreadable registry, admin store failure 500, fanout_from_outcomes only accepted event actions and swallows store failure. Mutation-proven: freshness window 300 to 86400 killed the replay pin; list-handler 500 to 200 killed the store-failure pin; both restored exactly. Suites: webhooks filter 88 passed/2 ignored, outbound 33 passed. Coverage isolated target, --all-features --ignore-run-fail (local PG suite still fails), twice: denominators identical 11195, webhook files identical both runs (webhooks.rs 656 to 701/948 = 73.95, outbound_webhooks.rs 560 to 577/808 = 71.41); crate total moved 8715 to 8806 between runs because another lane landed the PG fixture allowlist fix mid-window, so crate percent (77.85 to 78.66 vs baseline 76.64) is a moving-tree snapshot, not a settled figure. Remaining webhook holes are mostly PG arms (outbound registry/fanout PG, resolve_subscription_tenant PG branches) needing the CI PG service or a settled local PG.

## 2026-12-26 — modules-inventory non-positive/overflowing deduction refusal (Coding Agent #1 lane)

**Problem:** Below-target crates (bridge, core, cloud) were all dirty/owned with coverage in flight, so this slice took the clean stale-floor crate modules-inventory (floor 76.0 vs ~92 measured). Its stock handler accepted a non-positive sale quantity — deducting a negative quantity ADDS stock, zero silently succeeds — and computed the BOM deduction with unchecked multiplication, so an overflowing recipe total wrapped to a negative deduction and credited the ingredient, returning Ok. Non-positive recipe amounts cannot be stored (schema CHECK quantity_required > 0, verified while writing the test).

**Solution:** Red first (both tests failed: qty 0 returned Ok; i64::MAX recipe returned Ok), then guards in handle_line: qty <= 0 refuses as validation before any lookup, BOM total uses checked_mul and refuses on overflow; the transaction rollback leaves stock untouched. Commit `acd9f4c16` (pathspec, two files, nothing pushed; wtree-guard drift was other lanes' files, this lane's diff verified as only handlers.rs/handlers_tests.rs).

**Test counts:** modules-inventory 47 lib + 6 boundary + 1 doc passed, re-run immediately before commit; rustfmt --check --edition 2024 clean; cargo check clean.

**Coverage:** Isolated target dir, per-crate --all-features, twice identical denominators both sides: 187/203 = 92.12% before, 198/214 = 92.52% after (regions 87.54% -> 87.93%); the 11 new guard lines are fully covered. Floor proposal for the team-leader lane: modules-inventory 76.0 -> 90.5 (measured minus 2); floors file untouched here.

**Remaining risks:** Handler remains dead/test-only in production (handler-classification internal_helper), so this hardens a dormant path rather than a live one; uncovered lines are mostly error/derive arms in repository.rs and lib.rs Default. Bridge/core/cloud remain the below-target work once ownership clears.

## 2026-12-26 — kasirmu-core loyalty + popularity wave-2 pins

**Problem:** `db/loyalty.rs` (607/712 lines) and `db/popularity.rs`
(709/767) in the per-crate baseline: redeem refusals for missing,
pending and negative-total sales, null/dangling-tier earn fallback,
corrupt-row and insert-race fault paths, reversal token atomicity,
trend search/edit aggregation, means-cache malformed shapes and the
90-day window boundary had no pins. Probing the overflow boundary
found a real defect: `compute_points` saturated a hugely negative
product to `i64::MAX`, so a negative earn basis could become the
largest possible award instead of a refusal.

**Solution:** 21 new tests (11 loyalty, 10 popularity) asserting error
variants and unchanged balance/ledger/projection/score state:
tier-threshold crossing at exactly 100 lifetime points, null-tier
top-of-ladder details, exact-balance redemption at the sale total,
fallback earn rate, corrupt account/ledger/sale rows as `Db`,
earn/redeem/reversal insert and projection faults rolling back with
no token left behind, reversal overflow as `proportional_points`
Validation, tier threshold/colour boundaries; trend activity
bucketing with non-top exclusion and top-count clamping, date-bound
Validation and reversed windows, forecast tie ordering, malformed
means-cache degradation with global fallback, empty-catalog zero
means, search-over-edit full-pass ordering with exact blend values,
and batch/single write-fault rollback. One production line changed:
saturation in `compute_points` keeps the sign. Mutation proof:
redeem `>` to `>=`, trend search/edit swap, means global-fallback
removal, fallback rate 10 to 11, and reversal projection-rollback
removal each failed their pin; the saturation fix was red first
(`i64::MAX` where `i64::MIN` was asserted). Constraint-winner
recovery branches that need a second connection to observe are
pinned only for their single-connection behaviour (statement
rollback leaves no visible winner, fault surfaces, retry applies).

**Commits:** 573cd9654 (pathspec, three files, nothing pushed; this
journal entry is appended uncommitted because the journal carries
other lanes' uncommitted entries).

**Test counts:** 99/99 in `db::loyalty::tests` +
`db::popularity::tests` (21 new); rustfmt --check clean on the three
files. Coverage not re-measured this slice (shared tree); estimated
gain is roughly 55 of loyalty's 76 segment-uncovered lines and 32 of
popularity's 44, plus partial-region branches.

**Remaining risks:** Two-connection constraint-recovery returns
(earn/redeem winner, reversal replay token) remain unobserved;
points-to-minor overflow branches are unreachable at the 1:1 ratio;
unknown activity event types are excluded by the ledger CHECK
constraint, so those else-branches cannot be exercised. Per-crate
coverage re-measurement belongs to the lane that next runs the
canonical suite.

## 2026-12-26 — kasirmu-core refunds + gift cards money cluster (Wave-2 lane)

**Problem:** `db/refunds/credit.rs` sat at 231/342 covered lines with no sibling tests, `db/refunds.rs` had 47 uncovered and `db/gift_cards.rs` 92 (653/745) in the lane-A measurement. The uncovered residue was mostly money refusal arms — malformed deduction records, cumulative overflow, currency/store mismatch, corrupt-row reads — that `create_refund`'s own guards mask at the public door.

**Solution:** Test-only slice (commit `2e6a3ceec`, pathspec, nothing pushed): a new `refunds/credit_tests.rs` sibling (22 tests) wired by a `#[cfg(test)]` stub in `credit.rs` — verified excluded from the production-line ceiling by `verify-core-size.py`'s external-declaration stripping — plus 21 refund pins and 35 gift-card pins. Every refusal asserts the error variant/field and that stock, balances and rows are unchanged after rollback; corrupt-row and trigger-abort cases pin fail-closed Db errors and atomicity of the audit/receivable/tender writes. No production behaviour changed; no bug found (the uncollected-exceeds-total pair refuses via the cash ceiling even though `collected` itself goes negative).

**Test counts:** Scoped `test-tdd.sh -p crates/kasirmu-core` filters green immediately before commit: credit::tests 22, refunds::tests 102, gift_cards::tests 78. Three mutations killed and restored exactly: ingredient `qty_per_unit <= 0` to `< 0`, gift-card sale-currency `!=` to `==`, refund cash ceiling widened by 1000 minor units. rustfmt clean on the four files.

**Remaining risks:** Gain is an estimate (~110-120 newly covered lines across the three files; no coverage re-measure in the shared dirty tree). Residue is mostly unreachable arms: i128 line-total overflow, deduction qty re-reads behind the earlier validation, the in-transaction sale-vanished arm, and a few query-error `)?` segments. wtree-guard reported drift in other lanes' files only; this lane's diff was verified as its four files before committing.

## 2026-12-26 — core assignments + KDS cluster: corrupt-row map, instance doors, orphaned line tests wired

**Problem:** Per-crate coverage left `db/assignments.rs` at 344/459,
`db/kds_orders.rs` at 422/527 and `db/kds_lines.rs` with 43 uncovered
lines. The gaps were whole doors, not branches:
`list_assignments_map_with_corrupt` (the staff-list projection that must
name unreadable rows instead of rendering them as the widest scope) had
no core test, and neither did the routed/fanout KDS creators,
`list_kds_orders_for_instance` or `recall_kds_order_for_instance`.
Worse, `db/kds_lines_tests.rs` was not declared as a module anywhere —
its 17 tests had never run since the file landed after the declaration
was dropped for naming a then-missing file. One real defect surfaced:
`update_kds_order_items` for a missing ticket WITH structured lines
died on the `kds_line_items` foreign key and reported a database
failure, where the summary-only form correctly answers `NotFound`.

**Solution:** Eleven new tests plus the module declaration that wires
the orphaned line tests back in. Assignments: every corrupt column
shape (`scope_mode`, `scope_type`, `branch_scope`, `workspace_scope`)
is named in the corrupt list while readable rows keep their exact
sorted dimensions, the plain wrapper resurrects nothing, an empty
table is two empty answers, and corrupt `scope_type`/`workspace_scope`
refuse the scope verdict. KDS orders: routed (Some/None) and fanout
creation persist targets, the instance list hides other displays'
tickets while legacy untargeted tickets stay visible and the status
filter composes with visibility, cross-instance recall is `NotFound`
with the ticket left served, line replacement rolls back whole on a
schema-refused line, and the missing-ticket case now checks existence
inside the transaction and answers `NotFound` (red first: foreign-key
`Db` error). KDS lines: a missing sale is `NotFound`, not the empty
vec; `catatan` notes carry into ticket notes while ordinary modifiers
do not; line cancellation is terminal, same-state replay preserves
`started_at`, and batch line creation is atomic. Mutation proof:
dropping a corrupt-row push, removing the instance-visibility
condition, and removing the `catatan` arm each failed their pin and
were restored exactly (the visibility mutation fails on the unbound
`:iid` parameter rather than leaking rows, which still pins the
condition/bind coupling).

**Commits:** 64b763ce3 (pathspec, test-only plus the 16-line existence
check in `kds_orders.rs` and the 4-line module declaration in
`db/kds.rs`; nothing pushed). This journal entry is appended but left
uncommitted: the journal file already carries other lanes' uncommitted
entries, so a pathspec commit would sweep them in.

**Test counts:** 28 targeted tests green (11 new + 17 rewired), then
the full scoped modules `db::assignments::` + `db::kds::` at 200
passed, 0 failed, re-run immediately before committing. rustfmt
applied to the five touched files; the diff is insertion-only.
Coverage gain is estimated from the uncovered-line map (the whole
assignment-map function, the routed/fanout/list/recall doors and the
line refusal arms), not re-measured: the lane lock was heavily
contended and a fresh llvm-cov run belongs to the measuring lane.

**Remaining risks:** The remaining uncovered lines in the three files
are mostly database-error (`?`) arms and compare-and-set conflict
rows with no reachable trigger in a single connection. The rewired
line tests duplicate some `kds_tests.rs` coverage by design; merging
the two files is a separate cleanup. `create_kds_line_items` for a
missing order still reports the foreign-key database error rather
than `NotFound` — same shape as the fixed case, left for a sized
follow-up rather than widening this slice.

## 2026-12-26 — Stock query and product CRUD refusal coverage (wave-2)

**Problem:** `db/products_stock_query.rs` sat at 125/357 covered lines and
`db/products_crud.rs` at 838/934 in the wave-2 baseline. The uncovered stock
surface was the whole idempotent-create path
(`create_product_if_absent_in_tx` / `_with_tx`), the SKU/id/type lookups,
`insert_stock_movement_in_tx`, and the adjustment refusal arms; the CRUD gap
was the warehouse/location lists, the product-cache hit and invalidation
arms, invalid-currency refusals, and the product-type-switch stock
reconciliation.

**Solution:** Test-only. Twenty `wave2_` tests across the two sibling test
files pin: lookup hit/miss plus error propagation on corrupt rows (a blob
where text is expected surfaces `Db`, never a false miss); `get_stock` cache
hit; in-tx movement commit/rollback and its strict duplicate-id refusal
(unlike the standalone twin's `ON CONFLICT DO NOTHING`); create-if-absent
writing product + inventory + ledger + summary once, identical replay as a
no-op that does not reset live stock, every single-field divergent replay
(name, price, currency, category, barcode, type) as `Conflict{sku}`,
service/zero-stock writing no stock rows, absent-type replay recognising a
service product, and the SKU/name/price/initial-stock/currency refusals
writing nothing; adjustment unknown-SKU, negative-stock and overflow
refusals; warehouse lists excluding untracked types with per-location
quantities; store scope (global plus own, never another store's); empty
catalog and pagination edges; barcode trimming; cache hit plus invalidation
on create/update/attributes/track-serial/delete; create and update refusal
tables leaving rows untouched; attribute set-then-clear and empty-patch
no-op; track-serial and batch lookups including empty batches; type switch
refused while holding stock and reconciling archive/zero rows at zero; and
versioned delete reporting version + 1 with the ledger archived.

**Commits:** `1eb86d9a2` test(core): cover stock query and product CRUD
refusals (pathspec commit, two test files, +1185 lines; not pushed).

**Test counts:** Scoped `test-tdd.sh -p crates/kasirmu-core` runs:
`products_stock_query::tests` 14/14 and `products_crud::tests` 19/19 green
(20 new tests). Mutation proof, both killed with production files restored
hash-identical (sha256 verified): dropping the barcode term from the
idempotent-create payload comparison, and flipping the warehouse list filter
from `retail` to `service`. Estimated covered-line gain is roughly 170–210
lines across the two files; no coverage rerun was taken in this lane, so the
figure is an estimate from the baseline's uncovered-line list, not a
measurement.

**Remaining risks / follow-ups:** A few error arms stay uncovered by design
(the `product_type_by_id` database-error arm cannot be reached without
defeating its CHECK constraint, and the delete rows==0 arm is unreachable
after the existence read). No production bug was found; behaviour pinned is
current behaviour, including retail-at-zero create-if-absent writing no
inventory row where `create_product` writes an authoritative zero row — that
asymmetry between the two create doors is worth a deliberate ruling rather
than a silent change in a coverage lane.

## 2026-12-26 — cloud conflicts + quota_detector pins

- conflicts.rs (729/916 baseline): bacbfcbb8 adds sibling conflicts_tests.rs, 22 tests pinning pure helpers, decide arms, merge_additive_deltas refusals, SQLite chunk/upsert/load paths and public insert/list/resolve surface; 8/8 mutations killed; sync_store suite 102 passed. PG arms remain.
- quota_detector.rs (287/421 baseline): 262fe5533 adds 8 tests pinning process_violation dispatch arms via loopback SMTP relay, SQLite scan cycle, PG counts/check/tier fallback/error arms and PG cycle on a dedicated database; 6/6 mutations killed; quota suite 30 passed. Background loops remain unpinned.
- No bugs found in either; two observations left for ruling: disjoint-field customer AutoMerge payload fallback, and PG tenant discovery enumerating plans/queue/terminals only. Coverage re-measure deferred under load; nothing pushed.

## 2026-12-26 — kasirmu-core final coverage measurement after wave-2 slices

Measurement only; no code or floor edits, nothing pushed, entry left
uncommitted with the journal's other in-flight entries. All eight wave-2
commits verified ancestors of HEAD (settings 502a34a67, sales/tax
9b37365db, stock counts/transfers/inventory 132c19fd2, loyalty/popularity
573cd9654, recovery/provisioning c78bb201d, assignments/KDS 64b763ce3,
refunds/gift 2e6a3ceec, stock query/crud 1eb86d9a2). HEAD moved during the
window (1eb86d9a2 at start, 262fe5533 at suite start, 225c37aa5 at
coverage run 1, 327c223db at run 2) on other lanes' commits; the core tree
was clean at every checkpoint and the only core diff across the window is
17 insertions / 17 deletions in five files, so this is a moving-tree
snapshot with a stable core, not a settled-tree declaration. Serialised on
the sync-lane lock with the dedicated target dir
`/Volumes/External/cache/cargo-target-core-20261226-laneA`; other lanes'
cargo work was left running (nothing killed).

**Suite:** `cargo nextest run -p kasirmu-core --all-features
--no-fail-fast` green, 4711 passed / 2 skipped, no filter needed (the
kasirpkg test filtered at baseline ran clean).

**Per-crate measurement, twice** (dev profile, `--all-features`, profraw
clean before each, full JSON): run 1 **32332/36000 = 89.8111%** lines,
40212/47761 = 84.19% regions, 2726/3116 functions; run 2 **32328/36000 =
89.8000%** lines, 40211/47761 regions. Denominators identical (36000
lines, 47761 regions, 143 files); covered differs by 4 lines
(`db/receivables.rs` 479 vs 475, timing-sensitive). Phantom sanity clean:
no per-file denominator above the file's line count, no missing files.

**Against baseline** 30728/35935 = 85.51% (07:32 WIB): covered +1604/+1600,
denominator +65, +4.30 points. Per-crate gap to 90 is 68–72 covered lines
(32400 needed at this denominator). Canonical workspace estimate, assuming
the previously observed cross-crate exercise delta of roughly +1600
covered lines at a similar denominator carries over: about
33932/36000 = 94.3%, comfortably over the critical-90 target — with the
caveat that wave-2 may have covered lines cross-crate tests already
exercised, shrinking that delta; even a halved delta (+800) estimates
92.0%, and only +68 cross-crate lines are needed to clear 90, so the
canonical verdict is very likely met but still needs the settled-tree,
suite-green workspace rerun as formal evidence. Largest remaining
uncovered clusters: `sync_client.rs` 200 + `sync_auth.rs` 199,
`cache.rs` 179, `desktop_link.rs` 139 + `export.rs` 83, `db/staff.rs`
114, `db/recovery.rs` 113.

**Core-size ceiling:** `verify-core-size.py --json` FAILS at measured
41500 vs ceiling 40419 (delta +1081; db 31181 vs 30342, non-db 10319 vs
10077; per-file offenders `db/audit.rs` 1049 and
`platform/sync/src/daemon_tick.rs` 1058 against the 1000 limit). Wave-2
production changes are near-neutral as expected: +96/−36 raw lines, net
+60 across the eight commits (small bug fixes and wiring stubs; two
commits test-only). The growth since the ceiling was set at 486aa4371 is
other lanes' work (audit chain, gift-card settlement, licence entitlement,
kasirpkg bounds, staff scope, customer erasure), net +1938 raw production
lines; retiring or re-baselining that growth is a separate ruling, not a
coverage-lane edit.

## 2026-12-26 — cloud email_pg queue_worker + analytics pins (225c37aa5)

- Analytics: revenue profit arithmetic now saturates at i64 edges instead of panicking/wrapping on extreme PG bigint aggregates; margin and per-currency category normalisation extracted as pure helpers and pinned (refund-only zero margin, non-positive bucket stays 0, currencies never summed together); strict `parse_date` refusal arms pinned in new `analytics_tests.rs`.
- Queue worker: tenant ordering extracted (`order_active_tenants`: default first, alphabetical, deduped, empties dropped) and pinned; recipient blank-entry refusal by position, display-name dedupe, period week-edge/unknown-cadence buckets, deliver error PII shape, advisory-guard no-connection release, and undelivered-filter ordering pinned.
- Evidence: email_pg targeted suite 28 passed / 12 ignored (PG-gated), re-run green immediately before pathspec commit; three mutations killed (plain subtraction, dropped dedup, single-bucket category totals), restored exactly. Nothing pushed.
- Coverage re-measure queued serialized behind other lanes' llvm-cov runs in an isolated target dir; numbers to follow from `/tmp/emailpg-cov{1,2}.json` on the dev Mac once the queue drains. Baseline at slice start: queue_worker 249/375, analytics 79 uncovered.

## 2026-12-26 — platform-instance-guard refusal arms: 88.46 -> 95.06 (Coding Agent #1 lane)

**Problem:** platform-instance-guard sat at 69/78 = 88.46% against its 85
Platform/API target and 86.4 floor — a thin absolute margin on a 78-line
denominator, where two uncovered lines fire the floor. The uncovered lines
were the refusal arms: the lock-failure `Unusable` arm in `file_lock.rs`
and the `statvfs`/CString error arms plus the `volume_dir` no-parent arm in
`storage.rs`. Bridge was dirty with coverage in flight and core actively
owned, so this clean crate was the slice; measurement used an isolated
target dir.

**Solution:** Two refusal pins, one real bug. (1) A FIFO lock path opens
read-write but `flock` refuses ENOTSUP: pinned `Unusable` naming the lock
failure and path, never `Held` (which tells the caller to stand down
quietly) and never acquired without an OS lock. (2) Probing the storage
error arms found the bug: `get_disk_space` on a NUL-byte path resolved to
the nearest existing ancestor and silently measured that volume, so a
backup preflight could green-light a destination that can never exist.
`get_disk_space` now refuses a NUL-byte path as an `Err` naming the NUL
byte, before ancestor resolution. Both pins mutation-proven (lock error
mapped to `Held`, NUL check neutered — each new test failed, then green
after exact restore). The remaining uncovered storage lines (CString
conversion, `statvfs` failure, `volume_dir` no-parent) are defensive arms
unreachable behind ancestor resolution plus the NUL refusal on Unix;
left uncovered honestly rather than forced.

**Commits:** `d0198aeae` fix(instance-guard): refuse NUL-byte disk-space
paths (pathspec, 3 files, +76). Nothing pushed.

**Test counts:** 15 -> 17 passed, 0 failed. Coverage per-crate
`--all-features`, dev profile, profraw clean before each run, isolated
`CARGO_TARGET_DIR`: before 69/78 = 88.46%; after **77/81 = 95.06%** lines
(regions 94.34%), twice identical denominators and covered counts.
Denominator grew by the 3 new guard lines; covered +8. Floor proposal for
the team-leader lane: 86.4 -> 93.0 (measured 95.06 minus 2, rounded down);
`scripts/coverage-floors.json` not edited here.

**Remaining risks:** Windows arms of this crate remain unmeasured on this
host (named-mutex acquisition, `LockFileEx`, `GetDiskFreeSpaceExW`); the
NUL refusal is cross-platform but its test is Unix-gated because only Unix
paths can carry arbitrary bytes in a test fixture. `is_storage_low`
fail-open on an unmeasurable volume remains a documented characterization,
not endorsed, awaiting whoever wires it up.

## 2026-12-26 — kasirmu-core past the critical-tier 90 line target

**Problem:** Per-crate canonical measurement put kasirmu-core at
32332/36000 = 89.81% lines, 68 covered lines short of the critical-tier
90 target, with the cleanest residue in `db/staff.rs` (114 uncovered)
and `db/recovery.rs` (113 uncovered). The staff residue was whole
behaviour with no core test at all — `count_active_owners`,
`is_active_owner`, `get_user_display_names_batch`,
`list_staff_codes_map`, `clear_login_attempts` — not error plumbing.

**Solution:** Test-only slice, 14 new tests across `staff_tests.rs`,
`recovery_gate_tests.rs` and `recovery_inline_tests.rs` (+493 lines,
no production change, no floor/script edits). Staff pins: the
last-owner census counts only active owner rows; `is_active_owner`
resolves through the assignment (demotion and promotion), reads
unknown/inactive as `Ok(false)`, and fails closed with
`PermissionDenied` on a corrupt assignment; batch display names cover
empty/unknown/duplicate ids and cross the 200-id chunk boundary with
205 rows; the staff-code map agrees with single reads and excludes
uncoded and trashed rows; clearing login attempts touches only that
username; the display-name boundary is exactly 255 characters;
restore joins a caller transaction; and both `purge_expired_trash`
halves are attempted when the other half fails (trigger fault
injection each way). Recovery pins: a candidate with core tables but
no `schema_migrations` table is the restorable oldest state; restore
over a not-a-database live file succeeds with the corrupt bytes
preserved exactly in the pre-restore snapshot; and a blocked `-wal`
sidecar refuses at the snapshot step with the live file
byte-identical. One test was caught passing for the wrong reason
during mutation work — its "sidecar" assertion matched the scratch
directory label in the error path while the snapshot step had already
refused — and was reframed to pin the snapshot refusal it actually
exercises, with the exact message.

**Commits:** `193d06ee9` test(core): pin owner reads, staff codes and
restore refusals (pathspec, 3 test files, +493). Nothing pushed.

**Test counts:** Scoped `test-tdd.sh -p crates/kasirmu-core`: staff
89/89, recovery 34/34. Every pinned behaviour mutation-proven —
active-filter dropped, assignment ignored, first-chunk-only, trash
filter dropped, clear-all-usernames, 255/256 off-by-one, purge
short-circuit, oldest-state refusal, and snapshot degradation in both
directions — each reddening its test, production files restored
hash-identical afterwards. Canonical per-crate measurement once
(profraw clean, dedicated target dir, `--all-features`, dev profile):
**32421/36000 = 90.06% lines** (regions 40361/47761 = 84.51%), up
from 32332/36000 = 89.81% — covered +89, denominator identical, no
per-file denominator larger than its file (no phantom). Per file:
`db/staff.rs` 485 -> 561/599, `db/staff/login.rs` 111 -> 117/128,
`db/recovery.rs` 368 -> 376/481.

**Remaining risks:** The margin over 90.00 is 21 covered lines, so a
modest uncovered addition to core can pull it back under target; the
floor ratchet is for the team-leader lane to move, not edited here.
Recovery's remaining residue is mostly rollback-failure message arms
that need a swap to fail mid-flight; left for a dedicated slice
rather than forced. A `-shm` directory fixture hangs SQLite's busy
retry and must not be used to reach the sidecar-removal arm.

## 2026-12-26 — kasirmu-cloud Midtrans ledger Postgres arms pinned

**Problem:** `midtrans_ledger.rs` measured 113/242 = 46.69% lines; every
existing ledger test exercised the SQLite arm (`pg: None`). The Postgres
arms of `record_issue` / `lookup` / `mark_status` — the production money
path on a PG deployment — had no executed coverage, so the
replay-vs-collision verdict, the resolver-scoped pre-tenant lookup and
the three-status terminal guard (`settlement` / `capture` /
`amount_mismatch`) were proven only against SQLite. A PG-only divergence
(RLS tenant scoping, `ON CONFLICT` shape, parameter typing) would have
shipped silently.

**Solution:** Test-only slice, 9 new PG integration tests in
`midtrans_ledger_tests.rs` (+206 lines, no production change, no
floor/script edits), following the crate's established skip pattern
(ignored without the `pg-tests` feature, loud failure with it when the
resource is unreachable; unique order/tenant ids per process so parallel
tests sharing one database never collide on the primary key). Pins:
record/lookup roundtrip with all fields verbatim; unknown order is
`None`; identical retry absorbed as a replay; replay after settlement
keeps the terminal status; amount and cross-tenant collisions refused
with the original row unchanged; non-terminal statuses move freely and
settlement never downgrades; `amount_mismatch` never overwritten by a
redelivered settlement; `capture` terminal against later settlement;
marking an unknown order fabricates nothing. No bug found — the PG arms
behave as the SQLite pins claim. Two pins mutation-proven: dropping
`amount_mismatch` from the PG terminal-guard SQL reddens its test, and
bypassing the PG replay/collision check (`inserted == 0` arm) reddens
the collision test; production file restored hash-identical after each.

**Commits:** `8bcc9c736` test(cloud): pin Midtrans ledger Postgres arms
(replay, collision, terminal guard) (pathspec, 1 test file, +206).
Nothing pushed.

**Test counts:** Full crate suite green immediately before committing
(673 passed / 1 ignored in the main binary, up from 664; integration
binaries 5+3+1+6+11). Canonical per-crate measurement twice, identical
denominators (profraw clean, isolated target dir, `--all-features`, dev
profile, dedicated database dropped and recreated before each run):
kasirmu-cloud **8949/11237 = 79.64% → 9058/11237 = 80.61% lines**,
covered +109, denominator unchanged, no per-file denominator larger
than its file (no phantom). `midtrans_ledger.rs` 113/242 → 222/242 =
91.74%. Floor proposal for the team-leader lane: kasirmu-cloud floor
76.3 → 78.6 (measured 80.61 minus 2, rounded down); Critical target 90
unchanged, gap now 9.39 points (~1056 covered lines).

**Remaining risks:** Largest uncovered residue is now
`outbound_webhooks.rs` (231), `webhooks.rs` (219), `main.rs` (193),
`outbox.rs` (175) and `sync_store/conflicts.rs` (164); the ledger's
remaining 20 uncovered lines are error arms (connect/tx/commit
failures) that need fault injection rather than a live database. The
collision pin accepts either the collision or the vanished-row refusal
message, because under a restricted RLS role the other tenant's row is
invisible to the replay read — both are refusals with the original row
unchanged, which is the invariant that matters.

## 2026-12-26 — kasirmu-cloud Postgres image GC cycle pinned (Coding Agent #1 lane)

**Problem:** kasirmu-cloud measured 9058/11237 = 80.61% against its 90
Critical target, and `image_gc.rs` sat at 60/142 = 42.25%: the SQLite GC
cycle was pinned, but `run_image_gc_cycle_pg` — the arm a Postgres
deployment actually runs — had no executed coverage at all. The IMG-01
cross-tenant guard, the 24-hour grace period and file deletion were
proven only against SQLite, so a PG-only divergence (tenant listing,
cutoff comparison, still-referenced read) would have shipped silently.
Bridge was dirty with llvm-cov in flight and core actively owned, so
this clean below-target crate was the slice; measurement used an
isolated target dir and a dedicated database recreated before each run.

**Solution:** Test-only slice, 3 new tests in `image_gc_tests.rs`
(+190 lines, no production change, no floor/script edits). One combined
PG test (the cycle sweeps every tenant in the database, so parallel
fixtures would sweep each other): shared hash kept while another tenant
references it with the retiring tenant's row swept (IMG-01 on PG), lone
orphan past grace reclaimed row+file, recent orphan and active ref
spared, already-missing file swept without failing the cycle. Two
SQLite refusal arms: unreadable spine (table dropped) deletes nothing,
and an undeletable path (directory in place of the file) is left in
place while its row is swept and the cycle returns normally. No bug
found — the PG arm behaves as the SQLite pins claim. Two mutations
killed, production restored hash-identical after each: dropping the
IMG-01 `continue` in the PG cycle reddens the shared-file assertion,
and zeroing the grace constant reddens the recent-orphan assertion.

**Commits:** `6afb146c6` test(cloud): pin Postgres image GC cycle and
SQLite refusal arms (pathspec, 1 test file). Nothing pushed.

**Test counts:** Full crate suite green immediately before committing
(676 passed / 1 ignored in the main binary, up from 673; integration
binaries 5+3+1+6+11), rustfmt --check clean, cargo check clean.
Canonical per-crate measurement twice, identical denominators and
covered counts (profraw clean, isolated target dir, `--all-features`,
dev profile, dedicated database dropped and recreated before each
run): kasirmu-cloud **9058/11237 = 80.61% → 9102/11237 = 81.00%
lines** (regions 78.52%), covered +44, denominator unchanged, no
per-file denominator larger than its file (no phantom).
`image_gc.rs` 60/142 → 104/142 = 73.24%. Floor proposal for the
team-leader lane: kasirmu-cloud floor 76.3 → 79.0 (measured 81.00
minus 2, rounded down); Critical target 90 unchanged, gap now 9.00
points (~1011 covered lines).

**Remaining risks:** Largest uncovered residue is now
`outbound_webhooks.rs` (231), `webhooks.rs` (219), `main.rs` (193),
`outbox.rs` (175) and `sync_store/conflicts.rs` (164). The image GC
loop starters and the PG tenant-listing/gc error arms remain uncovered
(they need a failing pool, not a live database); the PG test follows
the established skip pattern, so a run without `pg-tests`/Postgres
reports it ignored rather than passing silently.
